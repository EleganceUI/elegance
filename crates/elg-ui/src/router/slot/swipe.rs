//! A swipe of two fingers to the right on a touch pad, which goes back: the page follows the fingers.

use super::stage::SharedStage;
use crate::events::{EventHandler, EventResult, ScrollEvent};
use crate::router::navigator::Navigator;
use crate::tree::{ElementId, WeakTreeRef};
use elg_animation::{Animated, Animation};
use elg_geometry::Rect;
use elg_platform::GesturePhase;
use std::cell::Cell;
use std::rc::Rc;

/// How far a swipe must go, as a share of the width, to go back when it is let go.
const COMMIT: f32 = 0.35;
/// How fast a swipe must be, in points a second, to go back whatever its distance.
const FLICK: f32 = 400.0;
/// How far back, in seconds, the speed of a swipe is taken from.
const VELOCITY_WINDOW: f64 = 0.1;
/// Fingers that rested this long, in seconds, before they were lifted did not flick.
const REST: f64 = 0.06;
/// For how long, in seconds, a page that changes takes over from the swipe that asked for it.
const TAKE_OVER: f64 = 1.0;

/// The motion of a page that a swipe let go of.
pub(super) fn settling() -> Animation {
    Animation::smooth(0.3)
}

/// How far the top page is moved by a swipe, as a share of the width.
pub(super) struct Swipe {
    offset: Animated<f32>,
    active: bool,
    /// The gesture under way is not a swipe back.
    declined: bool,
    /// Where the page was, and when, as a swipe that goes back was let go.
    let_go: Option<(f32, f64)>,
    moves: Vec<(f64, f32)>,
}

impl Default for Swipe {
    fn default() -> Self {
        Self {
            offset: Animated::new(0.0),
            active: false,
            declined: false,
            let_go: None,
            moves: Vec::new(),
        }
    }
}

impl Swipe {
    /// Whether the page below shows.
    pub(super) fn is_shown(&self) -> bool {
        self.active || self.offset.animating()
    }

    pub(super) fn is_moving(&self) -> bool {
        self.offset.animating()
    }

    pub(super) fn offset(&self) -> f32 {
        self.offset.current()
    }

    /// Ends the swipe, for a page that changes, and says from where that goes on if the swipe asked for it.
    pub(super) fn take_over(&mut self) -> Option<f32> {
        let let_go = self.let_go.take();

        self.active = false;
        self.offset.set(0.0, None);

        let_go
            .filter(|(_, at)| elg_core::seconds_now() - at < TAKE_OVER)
            .map(|(offset, _)| offset)
    }

    fn begin(&mut self) {
        self.declined = false;
        self.moves.clear();

        // A swipe whose end this never heard of is over.
        if std::mem::take(&mut self.active) {
            self.offset.set(0.0, None);
        }
    }

    /// Moves the page by `delta` points of `width`.
    fn follow(&mut self, delta: f32, width: f32, now: f64) {
        self.moves
            .retain(|(time, _)| *time >= now - VELOCITY_WINDOW);
        self.moves.push((now, delta));

        let next = (*self.offset.target() - delta / width).clamp(0.0, 1.0);

        self.offset.set(next, None);
    }

    /// The fingers are lifted: whether that goes back. The page returns to its place until it does.
    fn let_go(&mut self, cancelled: bool, now: f64) -> bool {
        let moved = *self.offset.target();
        let goes_back = !cancelled && moved > 0.0 && (moved > COMMIT || self.speed(now) > FLICK);

        self.active = false;
        self.let_go = goes_back.then(|| (moved, elg_core::seconds_now()));
        self.offset.set(0.0, Some(&settling()));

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
        let mut stage = self.stage.borrow_mut();

        if event.phase == GesturePhase::None || stage.below.is_none() || stage.is_changing() {
            return EventResult::NONE;
        }

        let swipe = &mut stage.swipe;

        // The coasting after a swipe goes on only for one that is in use.
        if event.momentum {
            return if swipe.active {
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

        if event.phase == GesturePhase::Began {
            swipe.begin();

            // Fingers down: scroll views under hear it too.
            if event.dx == 0.0 && event.dy == 0.0 {
                return EventResult::NONE;
            }
        }

        if swipe.declined {
            return EventResult::NONE;
        }

        if matches!(event.phase, GesturePhase::Ended | GesturePhase::Cancelled) {
            if !swipe.active {
                return EventResult::NONE;
            }

            let goes_back = swipe.let_go(event.phase == GesturePhase::Cancelled, now);

            drop(stage);

            if goes_back {
                self.navigator.back();
            }

            self.changed();

            return consumed(true);
        }

        // Sideways, with the fingers moving toward the start.
        if !swipe.active {
            if event.dx.abs() <= event.dy.abs() || event.dx >= 0.0 {
                swipe.declined = true;

                return EventResult::NONE;
            }

            swipe.active = true;
            swipe.offset.set(0.0, None);
        }

        swipe.follow(event.dx, frame.width.max(1.0), now);

        drop(stage);
        self.changed();

        consumed(true)
    }
}
