//! A swipe of two fingers to the right on a touch pad, which goes back: the page follows the fingers.

use super::room::Surroundings;
use super::stage::{SharedStage, Stage};
use crate::events::{EventHandler, EventResult, ScrollEvent};
use crate::router::navigator::Navigator;
use crate::tree::{ElementId, WeakTreeRef};
use elg_animation::{Animated, Animation, Spring};
use elg_geometry::Rect;
use elg_platform::GesturePhase;
use std::cell::Cell;
use std::rc::Rc;

/// How far fingers move, in points, before it is known which way they go.
const SLOP: f32 = 3.0;
/// How far a swipe must go, as a share of the width, to go back when the fingers rest as they are lifted.
const COMMIT: f32 = 0.35;
/// How fast fingers must be, in points a second, to say by themselves where the page goes.
const FLICK: f32 = 400.0;
/// How far back, in seconds, the speed of a swipe is taken from.
const VELOCITY_WINDOW: f64 = 0.1;
/// Fingers that rested this long, in seconds, before they were lifted did not flick.
const REST: f64 = 0.06;
/// How much of its way a page that was let go of has left as it is there, which is not seen.
const SETTLED: f64 = 0.001;

/// The motion of a page that was let go of with the share `way` of the width to go, at `speed` shares a second toward
/// where it goes: it goes on as fast as the fingers were.
pub(super) fn settling(way: f32, speed: f32) -> Animation {
    let spring = Spring::new(0.3, 1.0);
    let speed = if way > 0.001 {
        f64::from(speed / way).clamp(-10.0, 100.0)
    } else {
        0.0
    };
    let at = move |seconds: f64| spring.step(0.0, speed, 1.0, seconds).0;
    let duration = (1..=120)
        .map(|frame| f64::from(frame) / 120.0)
        .find(|seconds| at(*seconds) >= 1.0 - SETTLED)
        .unwrap_or(1.0);

    // A page does not go past its place.
    Animation::custom(move |share| at(share * duration).min(1.0), duration)
}

/// What the fingers on the touch pad do.
#[derive(Clone, Copy, PartialEq)]
enum Gesture {
    /// Not a swipe back.
    Other,
    /// They went this far, which does not say yet what it is.
    Open { dx: f32, dy: f32 },
    /// The page follows them.
    Swipe,
    /// They were lifted from a swipe back, and what the system coasts on is no scroll.
    Lifted,
}

/// A page that a swipe let go of for the one below.
pub(super) struct LetGo {
    /// How far it was moved, as a share of the width.
    pub at: f32,
    /// How fast, in shares of the width a second.
    pub speed: f32,
}

/// How far the top page is moved by a swipe, as a share of the width.
pub(super) struct Swipe {
    offset: Animated<f32>,
    gesture: Gesture,
    /// The width that the page moves across, in points.
    width: f32,
    /// How fast the page was as the fingers left it to go back, which the page that comes takes over.
    going_back: Option<f32>,
    moves: Vec<(f64, f32)>,
}

impl Default for Swipe {
    fn default() -> Self {
        Self {
            offset: Animated::new(0.0),
            gesture: Gesture::Other,
            width: 1.0,
            going_back: None,
            moves: Vec::new(),
        }
    }
}

impl Swipe {
    /// Whether the page below shows.
    pub(super) fn is_shown(&self) -> bool {
        self.gesture == Gesture::Swipe || self.offset.animating()
    }

    pub(super) fn is_moving(&self) -> bool {
        self.offset.animating()
    }

    pub(super) fn offset(&self) -> f32 {
        self.offset.current().clamp(0.0, 1.0)
    }

    /// Ends the swipe, for a page that changes, and says from where that goes on if the swipe asked for it.
    pub(super) fn take_over(&mut self) -> Option<LetGo> {
        let at = self.offset();
        let speed = self.going_back.take();

        self.offset.set(0.0, None);

        if self.gesture == Gesture::Swipe {
            self.gesture = Gesture::Lifted;
        }

        speed.filter(|_| at > 0.0).map(|speed| LetGo { at, speed })
    }

    /// Fingers came down.
    fn touch(&mut self) {
        // A swipe whose end this never heard of is over.
        if self.gesture == Gesture::Swipe {
            self.offset.set(0.0, Some(&settling(self.offset(), 0.0)));
        }

        self.gesture = Gesture::Open { dx: 0.0, dy: 0.0 };
    }

    /// Has the page follow the fingers from where it is, which can be on its way to its place.
    fn begin(&mut self, width: f32) {
        let at = self.offset();

        self.offset.set(at, None);
        self.gesture = Gesture::Swipe;
        self.width = width.max(1.0);
        self.going_back = None;
        self.moves.clear();
    }

    /// Moves the page by `delta` points.
    fn follow(&mut self, delta: f32, now: f64) {
        self.moves
            .retain(|(time, _)| *time >= now - VELOCITY_WINDOW);
        self.moves.push((now, delta));

        let next = (*self.offset.target() - delta / self.width).clamp(0.0, 1.0);

        self.offset.set(next, None);
    }

    /// The fingers are lifted: whether that goes back. The page returns to its place unless another takes over.
    fn let_go(&mut self, cancelled: bool, now: f64) -> bool {
        let at = self.offset();
        let speed = if cancelled { 0.0 } else { self.speed(now) };
        let goes_back = !cancelled
            && at > 0.0
            && if speed.abs() > FLICK {
                speed > 0.0
            } else {
                at > COMMIT
            };
        let share = speed / self.width;

        self.gesture = Gesture::Lifted;
        self.going_back = goes_back.then_some(share);
        self.offset.set(0.0, Some(&settling(at, -share)));

        goes_back
    }

    /// The speed toward going back, in points a second.
    fn speed(&self, now: f64) -> f32 {
        let [(first, _), rest @ .., (last, delta)] = self.moves.as_slice() else {
            return 0.0;
        };
        let span = last - first;

        if now - last >= REST || span <= 0.008 {
            return 0.0;
        }

        let distance: f32 = rest.iter().map(|(_, delta)| *delta).sum::<f32>() + delta;

        (-f64::from(distance) / span) as f32
    }
}

pub(super) struct SwipeHandler {
    stage: SharedStage,
    navigator: Navigator,
    tree: WeakTreeRef,
    slot: Rc<Cell<Option<ElementId>>>,
}

impl SwipeHandler {
    pub(super) fn new(stage: SharedStage, navigator: Navigator, tree: WeakTreeRef) -> Self {
        Self {
            stage,
            navigator,
            tree,
            slot: Rc::default(),
        }
    }

    /// Where the element of the slot is to be put once it is made.
    pub(super) fn place(&self) -> Rc<Cell<Option<ElementId>>> {
        self.slot.clone()
    }

    /// Adds a move to what the fingers did. Returns how far they went once that is a swipe back.
    fn decide(stage: &mut Stage, event: &ScrollEvent) -> Option<f32> {
        let Gesture::Open { dx, dy } = stage.swipe.gesture else {
            return None;
        };

        stage.below?;

        // It counts from where the page that is on its way is there.
        if stage.is_changing() && !stage.hurry() {
            stage.swipe.gesture = Gesture::Open { dx: 0.0, dy: 0.0 };

            return None;
        }

        let (dx, dy) = (dx + event.dx, dy + event.dy);

        if dx.abs().max(dy.abs()) < SLOP {
            stage.swipe.gesture = Gesture::Open { dx, dy };

            return None;
        }

        // Sideways, toward the start.
        if dx < 0.0 && dx.abs() > dy.abs() {
            return Some(dx);
        }

        stage.swipe.gesture = Gesture::Other;

        None
    }

    fn begin(&self, frame: Rect) {
        let around = self
            .tree
            .upgrade()
            .zip(self.slot.get())
            .map(|(tree, slot)| {
                let around = Surroundings::of(&tree, slot);
                let width = tree.layout(|layout| around.area(layout, slot).width);

                (around, width)
            });
        let mut stage = self.stage.borrow_mut();
        let (around, width) = around.unwrap_or_else(|| (Surroundings::default(), frame.width));

        stage.around = around;
        stage.swipe.begin(width);
    }

    fn lift(&self, cancelled: bool, now: f64) {
        let goes_back = self.stage.borrow_mut().swipe.let_go(cancelled, now);

        if goes_back {
            self.navigator.back();
        }

        self.changed();
    }

    fn changed(&self) {
        if let (Some(tree), Some(slot)) = (self.tree.upgrade(), self.slot.get()) {
            tree.invalidate_layout(slot);
        }
    }
}

impl EventHandler for SwipeHandler {
    fn scroll(&mut self, event: &ScrollEvent, frame: Rect) -> EventResult {
        let consumed = |redraw| EventResult {
            consumed: true,
            redraw,
            cancellable: false,
        };
        let gesture = self.stage.borrow().swipe.gesture;

        if event.momentum {
            return if gesture == Gesture::Lifted {
                consumed(false)
            } else {
                EventResult::NONE
            };
        }

        let now = if event.time > 0.0 {
            event.time
        } else {
            elg_core::seconds_now()
        };

        match event.phase {
            GesturePhase::None => return EventResult::NONE,
            GesturePhase::Began => self.stage.borrow_mut().swipe.touch(),
            GesturePhase::Changed => {}
            GesturePhase::Ended | GesturePhase::Cancelled => {
                if gesture != Gesture::Swipe {
                    return EventResult::NONE;
                }

                self.lift(event.phase == GesturePhase::Cancelled, now);

                return consumed(true);
            }
        }

        let moved = if self.stage.borrow().swipe.gesture == Gesture::Swipe {
            event.dx
        } else {
            // Until it is a swipe back, the scroll views around hear it too.
            let Some(moved) = Self::decide(&mut self.stage.borrow_mut(), event) else {
                return EventResult::NONE;
            };

            self.begin(frame);

            moved
        };

        self.stage.borrow_mut().swipe.follow(moved, now);
        self.changed();

        consumed(true)
    }
}
