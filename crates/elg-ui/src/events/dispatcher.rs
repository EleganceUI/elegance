//! Routes the pointer, keys and text of one window to the handlers of its views.
//!
//! The dispatcher holds the handlers it is in the middle of using, with the ids of their elements,
//! and not the elements: what it holds can go from the tree at any time, and is let go of, with a
//! cancel for what had begun, the next time the dispatcher is used.

use crate::events::focus::{FocusManager, is_stop};
use crate::events::target::EventTarget;
use crate::events::{
    EventPhase, EventResult, FocusRole, GesturePriority, KeyEvent, KeyKind, MagnifyEvent,
    PointerEvent, PointerKind, PointerStyle, RotateEvent, ScrollEvent, TextInputEvent,
};
use crate::tree::{ElementId, TreeRef};
use elg_core::{AppCode, report_app_exception, run_app_code, seconds_now};
use elg_geometry::{Point, Rect};
use elg_platform::{
    DropEvent, GesturePhase, InputEvent, Key, Modifiers, PointerButton, primary_modifier,
};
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

/// A gesture that recognizes alongside whatever has the press: it never takes it, and once it
/// recognizes it, gets the rest of the press beside whatever has it.
struct Companion {
    target: EventTarget,
    active: bool,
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
    /// Gesture recognizers watching the press that is down: high priority first, and each group
    /// innermost first.
    watchers: Vec<EventTarget>,
    /// Gestures that go along with the press without taking it.
    companions: Vec<Companion>,
    last_location: Point,
    pointer_inside: bool,
    /// Up and Down, Home and End move focus, as in menus.
    menu_navigation: bool,
    /// Where scrolling stays until it pauses: with the view that took its first event.
    wheel_latched: Option<EventTarget>,
    /// The scroll that is latched came in phases.
    wheel_phased: bool,
    last_wheel: f64,
    last_wheel_location: Point,
    /// Pinches and twists stay with the view that took their beginning.
    magnify_latched: Option<EventTarget>,
    rotate_latched: Option<EventTarget>,
    magnify_scale: f32,
    rotate_degrees: f32,
    /// What the window's selected text asked to have on the clipboard, until it is taken.
    copied: Option<String>,
    /// The drag from outside the app that is over the window.
    dropping: DropSession,
}

/// What is dragged over the window from outside, and the view it would land on.
#[derive(Default)]
struct DropSession {
    files: Vec<std::path::PathBuf>,
    text: Option<String>,
    location: Point,
    target: Option<(ElementId, crate::events::drop::DropBinding)>,
}

/// Tells the gesture that watched a press, whether the view is disabled or not, that it is over.
fn reset(target: &EventTarget) {
    target.with_real_recognizer(|recognizer| recognizer.reset());
}

/// How long a wheel gesture goes on without events.
const WHEEL_PAUSE: f64 = 0.5;
/// The pointer moving this far, this long after the wheel, ends the wheel gesture.
const WHEEL_MOVE_GRACE: f64 = 0.1;
const WHEEL_MOVE_SLOP: f32 = 4.0;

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
            watchers: Vec::new(),
            companions: Vec::new(),
            last_location: Point::default(),
            pointer_inside: false,
            menu_navigation: false,
            wheel_latched: None,
            wheel_phased: false,
            last_wheel: 0.0,
            last_wheel_location: Point::default(),
            magnify_latched: None,
            rotate_latched: None,
            magnify_scale: 1.0,
            rotate_degrees: 0.0,
            copied: None,
            dropping: DropSession::default(),
        }
    }

    /// The text to put on the clipboard that keys have asked for since this was last called.
    pub fn take_copied(&mut self) -> Option<String> {
        self.copied.take()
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
        let gestures = self
            .watchers
            .iter()
            .chain(self.companions.iter().map(|companion| &companion.target))
            .filter_map(|target| target.with_recognizer(|recognizer| recognizer.deadline()))
            .flatten();

        self.hovers
            .iter()
            .filter_map(|hover| hover.due)
            .chain(gestures)
            .min_by(f64::total_cmp)
    }

    /// The pointer moved over the window.
    pub fn pointer_moved(&mut self, location: Point) -> bool {
        self.pointer_moved_with(location, Modifiers::default())
    }

    /// The pointer moved while the keys of `modifiers` were held.
    pub fn pointer_moved_with(&mut self, location: Point, modifiers: Modifiers) -> bool {
        self.entry(self.in_press(), |this| this.moved(location, modifiers))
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

    /// Up and Down move focus like Tab and Shift+Tab, and Home and End go to the first and last
    /// stop, for the keys that nothing took: for menus.
    pub fn set_menu_navigation(&mut self, enabled: bool) {
        self.menu_navigation = enabled;
    }

    /// A key went down or up. It goes to the view that has focus and then to the views around
    /// it; with no focus, to the root of the window alone. What nothing takes, Tab moves focus
    /// with.
    pub fn key(&mut self, event: KeyEvent) -> bool {
        self.entry(false, |this| this.key_now(&event))
    }

    /// Text typed, or composed by an input method. It goes to the view that has focus and the
    /// views around it, and is dropped when nothing has focus.
    pub fn text_input(&mut self, event: &TextInputEvent) -> bool {
        self.entry(false, |this| this.text_now(event))
    }

    /// The wheel or a touch pad scrolled, with the location in the window.
    pub fn scroll(&mut self, event: ScrollEvent) -> bool {
        self.entry(false, |this| this.scroll_now(event))
    }

    /// A pinch. Its `scale` is worked out here, from the deltas since it began.
    pub fn magnify(&mut self, event: MagnifyEvent) -> bool {
        self.entry(false, |this| this.magnify_now(event))
    }

    /// A twist. Its `degrees` are worked out here, from the deltas since it began.
    pub fn rotate(&mut self, event: RotateEvent) -> bool {
        self.entry(false, |this| this.rotate_now(event))
    }

    /// A tap of two fingers, twice.
    pub fn two_finger_double_tap(&mut self, location: Point) -> bool {
        self.entry(false, |this| this.double_tap_now(location))
    }

    /// Gives the dispatcher what the platform says the user did.
    pub fn input(&mut self, event: &InputEvent) -> bool {
        match event {
            InputEvent::PointerMoved {
                position,
                modifiers,
            } => self.pointer_moved_with(Point::new(position.0, position.1), *modifiers),
            InputEvent::PointerButton {
                pressed,
                position,
                button,
                clicks,
                modifiers,
            } => {
                let kind = if *pressed {
                    PointerKind::Down
                } else {
                    PointerKind::Up
                };

                self.pointer_button(
                    kind,
                    Point::new(position.0, position.1),
                    *button,
                    *clicks,
                    *modifiers,
                )
            }
            InputEvent::PointerLeft => self.pointer_left(),
            InputEvent::Drop(event) => self.drop_event(event),
            InputEvent::Scroll {
                position,
                dx,
                dy,
                precise,
                phase,
                momentum,
                time,
                modifiers,
            } => {
                let mut scroll = ScrollEvent::new(Point::new(position.0, position.1), *dx, *dy);

                scroll.precise = *precise;
                scroll.phase = *phase;
                scroll.momentum = *momentum;
                scroll.time = *time;
                scroll.modifiers = *modifiers;

                self.scroll(scroll)
            }
            InputEvent::Magnify {
                position,
                amount,
                phase,
            } => self.magnify(MagnifyEvent {
                location: Point::new(position.0, position.1),
                scale: 1.0,
                delta: 1.0 + amount,
                phase: *phase,
            }),
            InputEvent::Rotate {
                position,
                degrees,
                phase,
            } => self.rotate(RotateEvent {
                location: Point::new(position.0, position.1),
                degrees: 0.0,
                delta: *degrees,
                phase: *phase,
            }),
            InputEvent::Key {
                pressed,
                key,
                modifiers,
                repeat,
            } => {
                let kind = if *pressed { KeyKind::Down } else { KeyKind::Up };
                let mut event = KeyEvent::new(kind, *key);

                event.modifiers = *modifiers;
                event.repeat = *repeat;

                self.key(event)
            }
            InputEvent::TextCommit(text) => self.text_input(&TextInputEvent::Commit(text.clone())),
            InputEvent::TextComposition { text, cursor } => {
                self.text_input(&TextInputEvent::Composition {
                    text: text.clone(),
                    cursor: *cursor,
                })
            }
        }
    }

    /// Tells the handlers whose hover delay has passed.
    pub fn tick(&mut self) -> bool {
        self.entry(self.in_press(), Self::tick_now)
    }

    /// After elements were added or removed: lets go of what has gone, and looks again at what
    /// is under the pointer.
    pub fn revalidate(&mut self) -> bool {
        self.entry(false, Self::hover_again)
    }

    /// Ends the press of views that became disabled, and takes focus from a view that cannot have
    /// it any more. Every other call does this first; this is for when no event comes, as when a
    /// timer disabled a view.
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
        self.captured.is_some() || !self.watchers.is_empty() || !self.companions.is_empty()
    }

    /// Runs the work of an entry point: effects wait, elements are not removed, what has gone
    /// from the tree is let go of first, and a handler that panics ends the event.
    fn entry(&mut self, press: bool, work: impl FnOnce(&mut Self) -> bool) -> bool {
        let _defer = DeferEffects::new();
        let _dispatch = self.tree.begin_dispatch();

        self.guarded(press, |this| {
            // What has gone, and what became disabled since the last event, lets go before this
            // one is delivered.
            let mut redraw = this.end_gone();

            redraw |= this.release_disabled_now();

            work(this) | redraw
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

        for watcher in std::mem::take(&mut self.watchers) {
            run_app_code(AppCode::EventHandler, || reset(&watcher));
        }

        for companion in std::mem::take(&mut self.companions) {
            run_app_code(AppCode::EventHandler, || {
                self.end_companion(&companion);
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

    /// What the user drags in from outside the app: the view under the pointer that takes it is
    /// the target, told when it becomes one and when it stops, and gets the drop at its end, with
    /// the place in its own coordinates. Files go to the innermost view that takes files, and text,
    /// when no view takes the files that are there, to the innermost that takes text.
    fn drop_event(&mut self, event: &DropEvent) -> bool {
        match event {
            DropEvent::Begin => {
                self.retarget(None);
                self.dropping = DropSession::default();
            }
            DropEvent::Position((x, y)) => {
                self.dropping.location = Point::new(*x, *y);
                self.retarget_here();
            }
            DropEvent::File(path) => {
                self.dropping.files.push(path.clone());
                self.retarget_here();
            }
            DropEvent::Text(text) => {
                self.dropping.text = Some(text.clone());
                self.retarget_here();
            }
            DropEvent::Cancelled => {
                self.retarget(None);
                self.dropping = DropSession::default();
            }
            DropEvent::Complete => self.drop_now(),
        }

        true
    }

    /// The target for what is dragged now, where it is now.
    fn retarget_here(&mut self) {
        let found = self.drop_target_at(self.dropping.location);

        self.retarget(found);
    }

    /// Makes `found` the target, and tells the one that was and the one that is.
    fn retarget(&mut self, found: Option<(ElementId, crate::events::drop::DropBinding)>) {
        let same = match (&self.dropping.target, &found) {
            (Some((before, _)), Some((now, _))) => before == now,
            (None, None) => true,
            _ => false,
        };

        if same {
            // The binding may have changed with the environment: the newest is the one used.
            self.dropping.target = found;

            return;
        }

        let before = std::mem::replace(&mut self.dropping.target, found);

        self.tell_targeted(before.as_ref().map(|(_, binding)| binding), false);
        self.tell_targeted(
            self.dropping
                .target
                .clone()
                .as_ref()
                .map(|(_, binding)| binding),
            true,
        );
    }

    fn tell_targeted(&self, binding: Option<&crate::events::drop::DropBinding>, targeted: bool) {
        if let Some(action) = binding.and_then(|binding| binding.targeted.clone()) {
            run_app_code(AppCode::EventHandler, || action(targeted));
        }
    }

    /// The view under `location` that takes what is dragged: the innermost that takes files if
    /// there are files and one does, else the innermost that takes text.
    fn drop_target_at(
        &self,
        location: Point,
    ) -> Option<(ElementId, crate::events::drop::DropBinding)> {
        let ids = self.tree.hit_test(self.root, location);
        let takes = |wants: fn(&crate::events::drop::DropBinding) -> bool| {
            ids.iter().rev().find_map(|id| {
                let binding = self.tree.event_target(*id)?.drop_binding()?;

                wants(&binding).then_some((*id, binding))
            })
        };
        let files = (!self.dropping.files.is_empty())
            .then(|| takes(|binding| binding.files.is_some()))
            .flatten();

        files.or_else(|| {
            self.dropping
                .text
                .is_some()
                .then(|| takes(|binding| binding.text.is_some()))
                .flatten()
        })
    }

    /// The drop is let go: the target is no longer one, and takes what was dropped.
    fn drop_now(&mut self) {
        let session = std::mem::take(&mut self.dropping);
        let Some((id, binding)) = session.target else {
            return;
        };

        self.tell_targeted(Some(&binding), false);

        let frame = self.tree.frame(id).unwrap_or_default();
        let at = Point::new(session.location.x - frame.x, session.location.y - frame.y);

        if !session.files.is_empty()
            && let Some(files) = binding.files
        {
            run_app_code(AppCode::EventHandler, || files(&session.files, at));
        } else if let (Some(text), Some(takes)) = (session.text, binding.text) {
            run_app_code(AppCode::EventHandler, || takes(&text, at));
        }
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

        for watcher in self.take_gone_watchers() {
            reset(&watcher);
        }

        for companion in self.take_gone_companions() {
            redraw |= self.end_companion(&companion);
        }

        let hovers = std::mem::take(&mut self.hovers);

        for hover in hovers {
            if self.tree.contains(hover.target.id()) {
                self.hovers.push(hover);
            } else if hover.reported {
                redraw |= hover.target.hover(false).redraw;
            }
        }

        let gone = |held: &Option<EventTarget>, tree: &TreeRef| {
            held.as_ref().is_some_and(|held| !tree.contains(held.id()))
        };

        if gone(&self.wheel_latched, &self.tree) {
            self.wheel_latched = None;
        }

        if gone(&self.magnify_latched, &self.tree)
            && let Some(latched) = self.magnify_latched.take()
        {
            redraw |= self.cancel_magnify(&latched);
        }

        if gone(&self.rotate_latched, &self.tree)
            && let Some(latched) = self.rotate_latched.take()
        {
            redraw |= self.cancel_rotate(&latched);
        }

        self.focus.release_gone();

        redraw
    }

    /// Tells the handler, as it is, that its pinch was cancelled.
    fn cancel_magnify(&self, target: &EventTarget) -> bool {
        let event = MagnifyEvent {
            location: self.last_location,
            scale: self.magnify_scale,
            delta: 1.0,
            phase: GesturePhase::Cancelled,
        };
        let result = target.with_real(|handler| handler.magnify(&event));

        self.drawn(target, result).redraw
    }

    fn cancel_rotate(&self, target: &EventTarget) -> bool {
        let event = RotateEvent {
            location: self.last_location,
            degrees: self.rotate_degrees,
            delta: 0.0,
            phase: GesturePhase::Cancelled,
        };
        let result = target.with_real(|handler| handler.rotate(&event));

        self.drawn(target, result).redraw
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
        let mut redraw = self.expire_watchers();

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

    fn moved(&mut self, location: Point, modifiers: Modifiers) -> bool {
        // Moving the mouse ends a wheel gesture, but not right after the wheel, when a hand on the
        // wheel moves it a little.
        let from = self.last_wheel_location;
        let apart = (location.x - from.x).hypot(location.y - from.y);

        if self.wheel_latched.is_some()
            && !self.wheel_phased
            && seconds_now() - self.last_wheel > WHEEL_MOVE_GRACE
            && apart > WHEEL_MOVE_SLOP
        {
            self.wheel_latched = None;
        }

        self.last_location = location;
        self.pointer_inside = true;

        let path = self.path_at(location);
        let mut redraw = self.update_hover(&path);

        if self.press_dead {
            // A press a handler threw in: the rest of it goes to no handler.
            return redraw;
        }

        redraw |= self.expire_watchers();

        let mut moved = PointerEvent::new(PointerKind::Move, location);

        moved.modifiers = modifiers;

        match self.captured.clone() {
            Some(captor) => {
                let result = self.deliver(&moved, &self.fresh(&captor));

                redraw |= result.redraw;
                self.consumed |= result.consumed;
            }
            None => {
                let mut hover = PointerEvent::new(PointerKind::Hover, location);

                hover.modifiers = modifiers;

                redraw |= self.bubble(&path, &hover);
            }
        }

        redraw | self.watch(&moved)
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
            // A long press that came due before the release takes it.
            redraw |= self.expire_watchers();
            redraw |= self.release(&path, &event);
            redraw |= self.watch(&event);

            self.watchers.clear();

            return redraw;
        }

        // A handler of hover that panicked has ended the press this one began.
        if self.press_dead {
            return redraw;
        }

        redraw |= self.clear_selection_outside(&path, &event);
        redraw |= self.focus_press(&path);
        redraw |= self.bubble(&path, &event);

        if event.kind == PointerKind::Down {
            redraw |= self.attach_gestures(&path, &event);
        }

        redraw
    }

    /// A press anywhere but in the window's selected text, with any button, ends its selection
    /// before the press is dispatched.
    fn clear_selection_outside(&mut self, path: &[EventTarget], event: &PointerEvent) -> bool {
        if event.kind != PointerKind::Down {
            return false;
        }

        let slot = self.focus.selection();

        match slot.selected() {
            Some(selected) if path.iter().any(|target| target.id() == selected) => false,
            _ => slot.clear(),
        }
    }

    /// The gestures under a press watch it: those inside the handler that took it, and those
    /// around it if it lets them. Gestures of high priority go first, and may take the press from
    /// any handler; those that go along with the press only watch.
    fn attach_gestures(&mut self, path: &[EventTarget], event: &PointerEvent) -> bool {
        for watcher in std::mem::take(&mut self.watchers) {
            reset(&watcher);
        }

        for companion in std::mem::take(&mut self.companions) {
            self.end_companion(&companion);
        }

        let captor = self.captured.as_ref().map(EventTarget::id);
        let mut high = Vec::new();
        // Innermost first: the views inside the captor come before it.
        let mut inside_captor = true;

        for target in path.iter().rev() {
            if Some(target.id()) == captor {
                inside_captor = false;
            }

            let Some(options) = target.with_recognizer(|recognizer| recognizer.options()) else {
                continue;
            };

            if options.simultaneous {
                self.companions.push(Companion {
                    target: target.clone(),
                    active: false,
                });
            } else if options.priority == GesturePriority::High {
                high.push(target.clone());
            } else if inside_captor || self.captured_cancellable {
                self.watchers.push(target.clone());
            }
        }

        high.append(&mut self.watchers);
        self.watchers = high;

        self.watch(event)
    }

    /// Shows the event of a press to the gestures that watch it. The first to recognize it takes
    /// it over, and those that go along with it see it too.
    fn watch(&mut self, event: &PointerEvent) -> bool {
        let mut redraw = false;

        for index in 0..self.companions.len() {
            let target = self.fresh(&self.companions[index].target);

            if self.companions[index].active {
                redraw |= self.deliver(event, &target).redraw;
            } else if self.observe(&target, event) {
                self.companions[index].active = true;
                redraw = true;
            }
        }

        if matches!(event.kind, PointerKind::Up | PointerKind::Cancel) {
            // The press is over; those that were still watching it reset with it.
            self.companions.clear();
        }

        for watcher in self.watchers.clone() {
            let target = self.fresh(&watcher);

            if self.observe(&target, event) {
                return self.take_press(&target);
            }
        }

        redraw
    }

    fn observe(&self, target: &EventTarget, event: &PointerEvent) -> bool {
        let local = self.local(event, target);
        let frame = self.frame_of(target);

        target
            .with_recognizer(|recognizer| recognizer.observe(&local, frame))
            .unwrap_or(false)
    }

    /// Lets the gestures whose time came take the press they were waiting for.
    fn expire_watchers(&mut self) -> bool {
        let now = seconds_now();
        let mut redraw = false;
        let due = |target: &EventTarget| {
            target
                .with_recognizer(|recognizer| recognizer.deadline())
                .flatten()
                .is_some_and(|deadline| deadline <= now)
        };

        for index in 0..self.companions.len() {
            let target = self.fresh(&self.companions[index].target);

            if !self.companions[index].active
                && due(&target)
                && target
                    .with_recognizer(|recognizer| recognizer.expire())
                    .unwrap_or(false)
            {
                self.companions[index].active = true;
                redraw = true;
            }
        }

        for watcher in self.watchers.clone() {
            let target = self.fresh(&watcher);

            if due(&target)
                && target
                    .with_recognizer(|recognizer| recognizer.expire())
                    .unwrap_or(false)
            {
                return self.take_press(&target);
            }
        }

        redraw
    }

    /// The gesture takes the press: whoever had it hears it ended, and the others that watched
    /// it start over.
    fn take_press(&mut self, winner: &EventTarget) -> bool {
        let previous = self
            .captured
            .replace(winner.clone())
            .filter(|previous| previous.id() != winner.id());

        if let Some(previous) = previous {
            self.deliver(&self.cancel_event(), &self.fresh(&previous));
        }

        for watcher in std::mem::take(&mut self.watchers) {
            if watcher.id() != winner.id() {
                reset(&watcher);
            }
        }

        self.captured_cancellable = false;

        true
    }

    fn take_gone_watchers(&mut self) -> Vec<EventTarget> {
        let (gone, kept) = std::mem::take(&mut self.watchers)
            .into_iter()
            .partition(|watcher| !self.tree.contains(watcher.id()));

        self.watchers = kept;

        gone
    }

    fn take_gone_companions(&mut self) -> Vec<Companion> {
        let (gone, kept) = std::mem::take(&mut self.companions)
            .into_iter()
            .partition(|companion| !self.tree.contains(companion.target.id()));

        self.companions = kept;

        gone
    }

    /// A gesture that went along with a press stops: one that was recognizing hears it was
    /// cancelled, one that was still watching starts over.
    fn end_companion(&self, companion: &Companion) -> bool {
        if companion.active {
            self.deliver(&self.cancel_event(), &companion.target).redraw
        } else {
            reset(&companion.target);

            false
        }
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

        let (disabled, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.watchers)
            .into_iter()
            .partition(|watcher| !self.fresh(watcher).enabled());

        self.watchers = kept;

        for watcher in disabled {
            reset(&self.fresh(&watcher));
        }

        let (disabled, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.companions)
            .into_iter()
            .partition(|companion| !self.fresh(&companion.target).enabled());

        self.companions = kept;

        for companion in disabled {
            let target = self.fresh(&companion.target);

            redraw |= self.end_companion(&Companion {
                target,
                active: companion.active,
            });
        }

        for kind in [GestureKind::Magnify, GestureKind::Rotate] {
            let disabled = self
                .latched(kind)
                .clone()
                .filter(|latched| !self.fresh(latched).enabled());

            if let Some(latched) = disabled {
                *self.latched(kind) = None;

                redraw |= match kind {
                    GestureKind::Magnify => self.cancel_magnify(&latched),
                    GestureKind::Rotate => self.cancel_rotate(&latched),
                };
            }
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

/// The gestures of two fingers that are followed from their beginning.
#[derive(Clone, Copy)]
enum GestureKind {
    Magnify,
    Rotate,
}

impl EventDispatcher {
    fn latched(&mut self, kind: GestureKind) -> &mut Option<EventTarget> {
        match kind {
            GestureKind::Magnify => &mut self.magnify_latched,
            GestureKind::Rotate => &mut self.rotate_latched,
        }
    }

    /// The handlers of the focused element and of what is around it, outermost first; with
    /// nothing focused, those of the root alone if `or_root`.
    fn route(&self, or_root: bool) -> Vec<EventTarget> {
        match self.focus.focused() {
            Some(focused) => self.chain_to(focused),
            None if or_root => self.tree.event_target(self.root).into_iter().collect(),
            None => Vec::new(),
        }
    }

    /// Offers an event to the handlers of a route, the capture phase from the outermost in and
    /// then the bubble phase from the innermost out, until one takes it. `offer` gives it to
    /// one handler.
    fn offer_along(
        &mut self,
        route: &[EventTarget],
        mut offer: impl FnMut(&mut Self, &EventTarget) -> EventResult,
    ) -> bool {
        let mut redraw = false;

        for phase in [EventPhase::Capture, EventPhase::Bubble] {
            let order: Vec<&EventTarget> = match phase {
                EventPhase::Capture => route.iter().collect(),
                EventPhase::Bubble => route.iter().rev().collect(),
            };

            for target in order.into_iter().filter(|target| target.phase() == phase) {
                let result = offer(self, target);
                let result = self.drawn(target, result);

                redraw |= result.redraw;

                if result.consumed {
                    self.consumed = true;

                    return redraw;
                }
            }
        }

        redraw
    }

    fn key_now(&mut self, event: &KeyEvent) -> bool {
        let route = self.route(true);
        let redraw = self.offer_along(&route, |_, target| target.key(event));

        if self.consumed {
            return redraw;
        }

        if let Some(redraw_selection) = self.selection_key(event) {
            return redraw | redraw_selection;
        }

        let held = &event.modifiers;
        let plain_tab = event.kind == KeyKind::Down
            && event.key == Key::Tab
            && !(held.control || held.alt || held.super_key);

        if plain_tab {
            return redraw | self.move_focus(!held.shift);
        }

        if self.menu_navigation && event.kind == KeyKind::Down {
            return redraw
                | match event.key {
                    Key::Down => self.move_focus(true),
                    Key::Up => self.move_focus(false),
                    Key::Home => self.focus_edge(true),
                    Key::End => self.focus_edge(false),
                    _ => false,
                };
        }

        redraw
    }

    /// Copies the selected text for the primary modifier with C, and selects all of it with A,
    /// when no handler took the key. None for any other key, or when the window has no selected
    /// text to do it to.
    fn selection_key(&mut self, event: &KeyEvent) -> Option<bool> {
        if event.kind != KeyKind::Down || event.modifiers != primary_modifier() {
            return None;
        }

        let slot = self.focus.selection();

        match event.key {
            Key::Letter('C') => {
                let text = slot.copy_text()?;

                self.copied = Some(text);
                self.consumed = true;

                Some(false)
            }
            Key::Letter('A') => {
                // The key is taken when the window has a selected text, even one with nothing to
                // select.
                slot.selected()?;

                self.consumed = true;

                Some(slot.select_all())
            }
            _ => None,
        }
    }

    /// Moves focus to the next stop in tree order, or the previous one, from the one that has it,
    /// or to the first or last when none has. It wraps around at the ends.
    fn move_focus(&mut self, forward: bool) -> bool {
        let order = self.focus.order(self.root);

        if order.is_empty() {
            return false;
        }

        let current = self
            .focus
            .focused()
            .and_then(|focused| order.iter().position(|id| *id == focused));
        let next = match current {
            None if forward => order[0],
            None => order[order.len() - 1],
            Some(index) if forward => order[(index + 1) % order.len()],
            Some(index) => order[(index + order.len() - 1) % order.len()],
        };

        // The dispatcher moved focus on its own.
        self.consumed = true;

        let moved = self.focus.focus(Some(next), true, true);

        // A view that takes focus is brought into sight by what scrolls it.
        self.tree.reveal(next) | moved
    }

    fn focus_edge(&mut self, first: bool) -> bool {
        let order = self.focus.order(self.root);
        let edge = if first { order.first() } else { order.last() };

        let Some(edge) = edge.copied() else {
            return false;
        };

        self.consumed = true;

        let moved = self.focus.focus(Some(edge), true, true);

        self.tree.reveal(edge) | moved
    }

    fn text_now(&mut self, event: &TextInputEvent) -> bool {
        let route = self.route(false);

        self.offer_along(&route, |_, target| target.text_input(event))
    }

    fn scroll_now(&mut self, mut event: ScrollEvent) -> bool {
        let location = event.location;
        let now = seconds_now();
        let phased = event.phase != GesturePhase::None;

        event.window_location = location;
        self.last_location = location;
        self.pointer_inside = true;

        // Fingers touching down start a gesture of their own, and so does a wheel that paused.
        let new_gesture = if phased {
            event.phase == GesturePhase::Began && !event.momentum
        } else {
            self.wheel_phased || now - self.last_wheel > WHEEL_PAUSE
        };

        if new_gesture {
            self.wheel_latched = None;
        }

        self.wheel_phased = phased;
        self.last_wheel = now;
        self.last_wheel_location = location;

        // Latched: to that view and the ones around it, wherever the pointer is. Otherwise to
        // what is under the pointer, and the view that takes it is latched.
        let path = match &self.wheel_latched {
            Some(latched) => self.chain_to(latched.id()),
            None => self.path_at(location),
        };

        self.offer_along(&path, |this, target| {
            let local = this.local_scroll(&event, target);
            let result = target.scroll(&local, this.frame_of(target));

            if result.consumed && this.wheel_latched.is_none() {
                this.wheel_latched = Some(target.clone());
            }

            result
        })
    }

    /// The scroll as the view sees it, where it was laid out.
    fn local_scroll(&self, event: &ScrollEvent, target: &EventTarget) -> ScrollEvent {
        let shift = self.tree.drawn_shift(target.id());

        ScrollEvent {
            location: Point::new(event.location.x - shift.x, event.location.y - shift.y),
            ..*event
        }
    }

    fn magnify_now(&mut self, mut event: MagnifyEvent) -> bool {
        self.magnify_scale = match event.phase {
            GesturePhase::Began => event.delta,
            _ => self.magnify_scale * event.delta,
        };
        event.scale = self.magnify_scale;

        self.last_location = event.location;

        self.follow(
            GestureKind::Magnify,
            event.location,
            event.phase,
            |target| target.magnify(&event),
        )
    }

    fn rotate_now(&mut self, mut event: RotateEvent) -> bool {
        self.rotate_degrees = match event.phase {
            GesturePhase::Began => event.delta,
            _ => self.rotate_degrees + event.delta,
        };
        event.degrees = self.rotate_degrees;

        self.last_location = event.location;

        self.follow(GestureKind::Rotate, event.location, event.phase, |target| {
            target.rotate(&event)
        })
    }

    /// The beginning of a pinch or twist goes to the innermost view under the pointer that takes
    /// it, and the rest to that one.
    fn follow(
        &mut self,
        kind: GestureKind,
        location: Point,
        phase: GesturePhase,
        deliver: impl Fn(&EventTarget) -> EventResult,
    ) -> bool {
        let mut redraw = false;

        if matches!(phase, GesturePhase::Began | GesturePhase::None) {
            *self.latched(kind) = None;

            for target in self.path_at(location).into_iter().rev() {
                let result = self.drawn(&target, deliver(&target));

                redraw |= result.redraw;

                if result.consumed {
                    self.consumed = true;
                    *self.latched(kind) = Some(target);

                    break;
                }
            }
        } else if let Some(latched) = self.latched(kind).clone() {
            let latched = self.fresh(&latched);

            let result = self.drawn(&latched, deliver(&latched));

            redraw = result.redraw;
            self.consumed |= result.consumed;
        }

        if matches!(phase, GesturePhase::Ended | GesturePhase::Cancelled) {
            *self.latched(kind) = None;
        }

        redraw
    }

    fn double_tap_now(&mut self, location: Point) -> bool {
        let mut redraw = false;

        for target in self.path_at(location).into_iter().rev() {
            let result = self.drawn(&target, target.two_finger_double_tap(location));

            redraw |= result.redraw;

            if result.consumed {
                self.consumed = true;

                break;
            }
        }

        redraw
    }
}
