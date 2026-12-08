//! Routes the pointer, keys and text of one window to the handlers of its views.
//!
//! The dispatcher holds the handlers it is in the middle of using, with the ids of their elements,
//! and not the elements: what it holds can go from the tree at any time, and is let go of, with a
//! cancel for what had begun, the next time the dispatcher is used.

use crate::events::{EventPhase, EventResult, FocusRole, PointerEvent, PointerKind, PointerStyle};
use crate::focus::{FocusManager, is_stop};
use crate::target::EventTarget;
use crate::tree::{ElementId, TreeRef};
use elg_core::{AppCode, report_app_exception, run_app_code, seconds_now};
use elg_geometry::{Point, Rect};
use elg_platform::{Modifiers, PointerButton};
use elg_reactive::DeferEffects;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// A handler the pointer is over, or that still has to hear that it left.
struct Hover {
    target: EventTarget,
    /// The pointer is over it now.
    over: bool,
    /// What its handler was last told.
    reported: bool,
    /// When to tell it `over`.
    due: Option<f64>,
}

/// The input of one window, as it reaches the views in it.
///
/// Each method that takes an event says whether the window needs a new frame. Handlers run while
/// effects are held back, and elements they remove go when the method is over: what they change
/// shows from the next time effects run.
pub struct EventDispatcher {
    tree: TreeRef,
    root: ElementId,
    focus: FocusManager,
    consumed: bool,
    /// Outermost first.
    hovers: Vec<Hover>,
    captured: Option<EventTarget>,
    /// Gestures around the captor may take its press.
    captured_cancellable: bool,
    /// A handler threw during this press: the rest of it goes to no handler.
    press_dead: bool,
    last_location: Point,
    pointer_inside: bool,
}

impl EventDispatcher {
    pub fn new(tree: &TreeRef, root: ElementId, focus: FocusManager) -> Self {
        Self {
            tree: tree.clone(),
            root,
            focus,
            consumed: false,
            hovers: Vec::new(),
            captured: None,
            captured_cancellable: false,
            press_dead: false,
            last_location: Point::default(),
            pointer_inside: false,
        }
    }

    pub fn focus(&self) -> &FocusManager {
        &self.focus
    }

    /// Whether the event of the last call that takes one was handled: a handler took it, or the
    /// dispatcher acted on it itself. False when nothing heard it. A call a handler threw in
    /// counts as handled.
    pub fn consumed(&self) -> bool {
        self.consumed
    }

    /// Whether the pointer is over the window.
    pub fn pointer_inside(&self) -> bool {
        self.pointer_inside
    }

    /// The shape of the pointer where it is: that of the innermost view under it with one, or
    /// along the view a press is captured by while it is.
    pub fn pointer_style(&self) -> PointerStyle {
        let targets = match &self.captured {
            Some(captor) => self.chain_to(captor.id()),
            None => self.path_at(self.last_location),
        };

        targets
            .iter()
            .rev()
            .map(|target| target.pointer_style(self.last_location))
            .find(|style| *style != PointerStyle::Automatic)
            .unwrap_or(PointerStyle::Arrow)
    }

    /// Whether pressing at `location` moves the window: the innermost handler there is a window
    /// drag area.
    pub fn drags_window_at(&self, location: Point) -> bool {
        self.path_at(location)
            .last()
            .is_some_and(EventTarget::drags_window)
    }

    /// When the next change of hover is due, on the clock of [`seconds_now`].
    pub fn next_deadline(&self) -> Option<f64> {
        self.hovers
            .iter()
            .filter_map(|hover| hover.due)
            .min_by(f64::total_cmp)
    }

    /// The pointer moved over the window.
    pub fn pointer_moved(&mut self, location: Point) -> bool {
        self.entry(self.in_press(), |this| this.moved(location))
    }

    /// A button of the pointer went down or up. Clicks are counted by the platform.
    pub fn pointer_button(
        &mut self,
        kind: PointerKind,
        location: Point,
        button: PointerButton,
        click_count: u32,
        modifiers: Modifiers,
    ) -> bool {
        self.entry(true, |this| {
            let mut event = PointerEvent::new(kind, location);

            event.button = button;
            event.click_count = click_count;
            event.modifiers = modifiers;

            this.button(event)
        })
    }

    /// The pointer left the window. A press that is going on keeps the pointer.
    pub fn pointer_left(&mut self) -> bool {
        self.entry(false, |this| {
            this.pointer_inside = false;

            this.update_hover(&[])
        })
    }

    /// Tells the handlers whose hover delay has passed.
    pub fn tick(&mut self) -> bool {
        self.entry(self.in_press(), Self::tick_now)
    }

    /// Looks again at what is under the pointer where it was last, as when content moved under
    /// it.
    pub fn refresh_hover(&mut self) -> bool {
        self.entry(false, Self::hover_again)
    }

    /// After elements were added or removed: lets go of what has gone, and looks again at what
    /// is under the pointer.
    pub fn revalidate(&mut self) -> bool {
        self.entry(false, Self::hover_again)
    }

    /// Call each frame after effects have run: ends the press of views that became disabled, and
    /// takes focus from a view that cannot have it any more.
    pub fn release_disabled(&mut self) -> bool {
        self.entry(self.in_press(), Self::release_disabled_now)
    }

    fn hover_again(&mut self) -> bool {
        if !self.pointer_inside {
            return false;
        }

        let path = self.path_at(self.last_location);

        self.update_hover(&path)
    }

    fn in_press(&self) -> bool {
        self.captured.is_some()
    }

    /// Runs the work of an entry point: effects wait, elements are not removed, what has gone
    /// from the tree is let go of first, and a handler that panics ends the event.
    fn entry(&mut self, press: bool, work: impl FnOnce(&mut Self) -> bool) -> bool {
        let _defer = DeferEffects::new();
        let _dispatch = self.tree.begin_dispatch();

        self.guarded(press, |this| {
            let gone = this.end_gone();

            work(this) | gone
        })
    }

    /// Runs `work`. A handler that panics ends the event there: the panic is reported, as that of
    /// an event handler, and the event counts as handled, so that nothing else is done for it. If
    /// it happened in a press, the press ends too. Outside an app run the panic goes on to the
    /// caller after that.
    fn guarded(&mut self, press: bool, work: impl FnOnce(&mut Self) -> bool) -> bool {
        self.consumed = false;

        match catch_unwind(AssertUnwindSafe(|| work(self))) {
            Ok(redraw) => redraw,
            Err(payload) => {
                if press {
                    self.end_press();
                }

                self.consumed = true;

                report_app_exception(elg_core::AppException::new(payload), AppCode::EventHandler);

                true
            }
        }
    }

    /// The rest of the press goes to no handler: its captor hears that it ended.
    fn end_press(&mut self) {
        self.press_dead = true;

        if let Some(captor) = self.captured.take() {
            let cancel = self.cancel_event();

            run_app_code(AppCode::EventHandler, || {
                self.deliver(&cancel, &captor);
            });
        }
    }

    fn cancel_event(&self) -> PointerEvent {
        PointerEvent::new(PointerKind::Cancel, self.last_location)
    }

    /// The elements of the path that have handlers, outermost first, for a point.
    fn path_at(&self, location: Point) -> Vec<EventTarget> {
        self.tree
            .hit_test(self.root, location)
            .into_iter()
            .filter_map(|id| self.tree.event_target(id))
            .collect()
    }

    /// The handlers of the element and of what is above it, outermost first.
    fn chain_to(&self, id: ElementId) -> Vec<EventTarget> {
        let mut chain = Vec::new();
        let mut next = Some(id);

        while let Some(id) = next {
            chain.extend(self.tree.event_target(id));
            next = self.tree.parent(id);
        }

        chain.reverse();

        chain
    }

    /// The target as it is now, or as it was if its element has gone.
    fn fresh(&self, target: &EventTarget) -> EventTarget {
        self.tree
            .event_target(target.id())
            .unwrap_or_else(|| target.clone())
    }

    /// Lets go of what has gone from the tree, with the end that the handlers that are still
    /// there can be told of.
    fn end_gone(&mut self) -> bool {
        let mut redraw = false;

        if let Some(captor) = self
            .captured
            .take_if(|captor| !self.tree.contains(captor.id()))
        {
            redraw |= self.deliver(&self.cancel_event(), &captor).redraw;
        }

        let hovers = std::mem::take(&mut self.hovers);

        for hover in hovers {
            if self.tree.contains(hover.target.id()) {
                self.hovers.push(hover);
            } else if hover.reported {
                redraw |= hover.target.hover(false).redraw;
            }
        }

        self.focus.release_gone();

        redraw
    }

    /// The event as the element sees it: where the element was laid out, which differs from where
    /// it is drawn and hit below what was offset.
    fn local(&self, event: &PointerEvent, target: &EventTarget) -> PointerEvent {
        let shift = self.tree.drawn_shift(target.id());

        PointerEvent {
            location: Point::new(event.location.x - shift.x, event.location.y - shift.y),
            ..*event
        }
    }

    fn frame_of(&self, target: &EventTarget) -> Rect {
        self.tree.frame(target.id()).unwrap_or_default()
    }

    /// Gives `event` to the handler, in the coordinates it was laid out in. A handler that asks
    /// for a redraw changed what its element draws.
    fn deliver(&self, event: &PointerEvent, target: &EventTarget) -> EventResult {
        let result = target.pointer(&self.local(event, target), self.frame_of(target));

        self.drawn(target, result)
    }

    fn drawn(&self, target: &EventTarget, result: EventResult) -> EventResult {
        if result.redraw {
            self.tree.invalidate_paint(target.id());
        }

        result
    }

    fn update_hover(&mut self, path: &[EventTarget]) -> bool {
        let now = seconds_now();

        for index in 0..self.hovers.len() {
            let over = path
                .iter()
                .any(|target| target.id() == self.hovers[index].target.id());

            self.hovers[index].over = over;
            self.schedule(index, now);
        }

        for target in path {
            if self
                .hovers
                .iter()
                .any(|hover| hover.target.id() == target.id())
            {
                continue;
            }

            self.hovers.push(Hover {
                target: target.clone(),
                over: true,
                reported: false,
                due: None,
            });
            self.schedule(self.hovers.len() - 1, now);
        }

        // A handler that throws here ends the hover, as it does for a tick of its own.
        let press = self.in_press();

        self.guarded(press, Self::tick_now)
    }

    /// Plans telling the handler of a change, or cancels a plan that was undone, as when the
    /// pointer left before the delay to enter had passed.
    fn schedule(&mut self, index: usize, now: f64) {
        let hover = &self.hovers[index];

        if hover.over == hover.reported {
            self.hovers[index].due = None;
        } else if hover.due.is_none() {
            let delay = self.fresh(&hover.target).hover_delay();
            let wait = if hover.over { delay.enter } else { delay.exit };

            self.hovers[index].due = Some(now + wait);
        }
    }

    fn tick_now(&mut self) -> bool {
        let now = seconds_now();
        let mut redraw = false;

        // The pointer leaves from the innermost view out, and enters from the outermost in.
        for index in (0..self.hovers.len()).rev() {
            if self.hovers[index].due.is_some_and(|due| due <= now) && !self.hovers[index].over {
                self.hovers[index].reported = false;
                self.hovers[index].due = None;

                redraw |= self.tell_hover(index, false);
            }
        }

        for index in 0..self.hovers.len() {
            if self.hovers[index].due.is_some_and(|due| due <= now) && self.hovers[index].over {
                self.hovers[index].reported = true;
                self.hovers[index].due = None;

                redraw |= self.tell_hover(index, true);
            }
        }

        // What the pointer is off, and has nothing left to hear, is forgotten.
        self.hovers
            .retain(|hover| hover.over || hover.reported || hover.due.is_some());

        redraw
    }

    fn tell_hover(&self, index: usize, inside: bool) -> bool {
        let target = self.fresh(&self.hovers[index].target);

        self.drawn(&target, target.hover(inside)).redraw
    }

    /// Offers the event to the handlers of the path: first those of the capture phase from the
    /// outermost in, then those of the bubble phase from the innermost out. The first to take it
    /// ends it, and a press that is taken is captured by that handler.
    fn bubble(&mut self, path: &[EventTarget], event: &PointerEvent) -> bool {
        let mut redraw = false;

        for phase in [EventPhase::Capture, EventPhase::Bubble] {
            let order: Vec<&EventTarget> = match phase {
                EventPhase::Capture => path.iter().collect(),
                EventPhase::Bubble => path.iter().rev().collect(),
            };

            for target in order {
                if target.phase() != phase {
                    continue;
                }

                let result = self.deliver(event, target);

                redraw |= result.redraw;

                if !result.consumed {
                    continue;
                }

                self.consumed = true;

                if event.kind == PointerKind::Down {
                    // A press taken while another view holds the pointer: that one hears that
                    // its press is over first.
                    let previous = self.captured.take().filter(|p| p.id() != target.id());

                    if let Some(previous) = previous {
                        let cancel = PointerEvent::new(PointerKind::Cancel, event.location);

                        redraw |= self.deliver(&cancel, &previous).redraw;
                    }

                    self.captured = Some(target.clone());
                    self.captured_cancellable = result.cancellable;
                }

                return redraw;
            }
        }

        redraw
    }

    fn moved(&mut self, location: Point) -> bool {
        self.last_location = location;
        self.pointer_inside = true;

        let path = self.path_at(location);
        let mut redraw = self.update_hover(&path);

        if self.press_dead {
            // A press a handler threw in: the rest of it goes to no handler.
            return redraw;
        }

        let moved = PointerEvent::new(PointerKind::Move, location);

        match self.captured.clone() {
            Some(captor) => {
                let result = self.deliver(&moved, &self.fresh(&captor));

                redraw |= result.redraw;
                self.consumed |= result.consumed;
            }
            None => {
                let hover = PointerEvent::new(PointerKind::Hover, location);

                redraw |= self.bubble(&path, &hover);
            }
        }

        redraw
    }

    fn button(&mut self, event: PointerEvent) -> bool {
        self.last_location = event.location;
        self.pointer_inside = true;

        if event.kind == PointerKind::Down {
            self.press_dead = false;
        }

        let path = self.path_at(event.location);
        let mut redraw = self.update_hover(&path);

        // A press that a handler threw in: the rest of it goes to no handler.
        if event.kind == PointerKind::Up && std::mem::take(&mut self.press_dead) {
            return redraw;
        }

        if event.kind == PointerKind::Up {
            return redraw | self.release(&path, &event);
        }

        redraw |= self.focus_press(&path);

        redraw | self.bubble(&path, &event)
    }

    /// The release goes to the captor, wherever the pointer is, or else along the path.
    fn release(&mut self, path: &[EventTarget], event: &PointerEvent) -> bool {
        self.captured_cancellable = false;

        match self.captured.take() {
            Some(captor) => {
                let result = self.deliver(event, &self.fresh(&captor));

                self.consumed |= result.consumed;

                result.redraw
            }
            None => self.bubble(path, event),
        }
    }

    /// Pressing focuses the innermost view under the pointer that can take it, without the ring,
    /// or, where there is none, takes focus away. Inside a view that is not focusable, focus stays.
    fn focus_press(&mut self, path: &[EventTarget]) -> bool {
        if path
            .iter()
            .any(|target| target.focus_role() == FocusRole::Blocks)
        {
            return false;
        }

        let target = path
            .iter()
            .rev()
            .find(|target| is_stop(&self.tree, target.id(), target))
            .map(EventTarget::id);

        self.focus.focus(target, false, false)
    }

    fn release_disabled_now(&mut self) -> bool {
        let mut redraw = false;

        // The target is looked at as it is now, and a disabled one hears that its press is over.
        if let Some(captor) = self.captured.clone()
            && !self.fresh(&captor).enabled()
        {
            self.captured = None;

            redraw |= self
                .deliver(&self.cancel_event(), &self.fresh(&captor))
                .redraw;
        }

        // Focus leaves a view that cannot have it any more.
        if let Some(focused) = self.focus.focused()
            && !self
                .tree
                .event_target(focused)
                .is_some_and(|target| is_stop(&self.tree, focused, &target))
        {
            redraw |= self.focus.focus(None, false, false);
        }

        redraw
    }
}
