//! The handlers that views are given with modifiers, and the modifiers.

use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::events::callback;
use crate::events::event_element::handling;
use crate::events::event_element::{
    DisabledKey, EventElement, InControlKey, PointerStyleGivenKey, handled, handled_marking,
    handler_ref,
};
use crate::events::focus::{FocusKey, FocusScopeHandler};
use crate::events::focus_ring::Ring;
use crate::events::target::EventBinding;
use crate::events::{
    ClickEvent, ClickOptions, EventHandler, EventPhase, EventResult, FocusRole, HoverDelay,
    KeyEvent, KeyKind, PointerEvent, PointerKind, PointerStyle, PressEvent, ScrollEvent,
    TextInputEvent, contains,
};
use crate::ext::ModifierFn;
use crate::tree::{Change, ElementId};
use crate::view::{LowerContext, View, ViewNode};
use elg_geometry::{Point, Rect};
use elg_platform::{Key, Modifiers, PointerButton};
use elg_reactive::{Binding, State, effect, untrack};
use std::cell::Cell;
use std::rc::Rc;

pub(crate) fn mark_in_control(environment: &mut EnvironmentValues) {
    environment.set::<InControlKey>(true);
}

fn mark_pointer_style_given(environment: &mut EnvironmentValues) {
    environment.set::<PointerStyleGivenKey>(true);
}

/// Where `location` is from the top left corner of `frame`.
fn relative(location: Point, frame: Rect) -> Point {
    Point::new(location.x - frame.x, location.y - frame.y)
}

pub(crate) struct ClickHandler {
    pub(crate) action: Rc<dyn Fn(&ClickEvent)>,
    pub(crate) options: ClickOptions,
    pub(crate) pressed: bool,
}

impl EventHandler for ClickHandler {
    fn takes_double_click(&self, event: &PointerEvent) -> bool {
        let count = self.options.count;

        count > 1 && event.button == self.options.button && event.click_count.is_multiple_of(count)
    }

    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        if event.kind == PointerKind::Cancel {
            self.pressed = false;

            return EventResult::NONE;
        }

        if event.button != self.options.button {
            return EventResult::NONE;
        }

        let count = self.options.count.max(1);

        match event.kind {
            PointerKind::Down => {
                // A handler for more clicks leaves the first ones to the handlers outside it.
                if event.click_count < count {
                    return EventResult::NONE;
                }

                self.pressed = true;

                EventResult {
                    consumed: true,
                    cancellable: true,
                    ..EventResult::NONE
                }
            }
            PointerKind::Up => {
                let counts =
                    event.click_count >= count && (event.click_count - count).is_multiple_of(count);
                let fire = self.pressed && contains(frame, event.location) && counts;

                self.pressed = false;

                if fire {
                    (self.action)(&ClickEvent {
                        location: relative(event.location, frame),
                        window_location: event.window_location,
                        button: event.button,
                        modifiers: event.modifiers,
                        click_count: event.click_count,
                    });
                }

                EventResult::consumed()
            }
            _ => EventResult::NONE,
        }
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();
        self.options = other.options;

        true
    }
}

struct HoverHandler {
    action: Rc<dyn Fn(bool)>,
    delay: Option<HoverDelay>,
}

impl EventHandler for HoverHandler {
    fn hover(&mut self, inside: bool) -> EventResult {
        (self.action)(inside);

        EventResult::NONE
    }

    fn hover_delay(&self) -> Option<HoverDelay> {
        self.delay
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();
        self.delay = other.delay;

        true
    }
}

pub(crate) struct HoverBindingHandler {
    pub(crate) binding: Binding<bool>,
    pub(crate) hovered: bool,
}

impl Drop for HoverBindingHandler {
    fn drop(&mut self) {
        if self.hovered {
            self.binding.set(false);
        }
    }
}

impl EventHandler for HoverBindingHandler {
    fn hover(&mut self, inside: bool) -> EventResult {
        self.hovered = inside;
        self.binding.set(inside);

        EventResult::NONE
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.binding = other.binding;

        if self.hovered && self.binding.is_alive() && !untrack(|| self.binding.get()) {
            self.binding.set(true);
        }

        true
    }
}

pub(crate) struct HoverPositionHandler {
    pub(crate) action: Rc<dyn Fn(Option<Point>)>,
    pub(crate) last_position: Option<Point>,
}

impl EventHandler for HoverPositionHandler {
    fn phase(&self) -> EventPhase {
        EventPhase::Capture
    }

    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay::default())
    }

    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        if event.kind == PointerKind::Hover {
            let local = relative(event.location, frame);

            if self.last_position != Some(local) {
                self.last_position = Some(local);
                (self.action)(Some(local));
            }
        }

        EventResult::NONE
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        if !inside && self.last_position.take().is_some() {
            (self.action)(None);
        }

        EventResult::NONE
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();

        true
    }
}

struct KeyHandler {
    action: Rc<dyn Fn(&KeyEvent) -> bool>,
    phase: EventPhase,
}

impl EventHandler for KeyHandler {
    fn key(&mut self, event: &KeyEvent) -> EventResult {
        EventResult::consumed_if((self.action)(event))
    }

    fn phase(&self) -> EventPhase {
        self.phase
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();
        self.phase = other.phase;

        true
    }
}

struct KeepsFocusHandler;

impl EventHandler for KeepsFocusHandler {
    fn focus_role(&self) -> FocusRole {
        FocusRole::KeepsOnPress
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        other
            .as_any_handler()
            .is_some_and(|other| other.is::<Self>())
    }
}

/// Lets a press on the view or inside it leave focus where it is, though Tab comes to what is in it.
pub(crate) fn keeps_focus_on_press(view: View) -> View {
    handled(view, |_| handler_ref(KeepsFocusHandler))
}

pub(crate) struct CommandHandler {
    pub(crate) action: Rc<dyn Fn(&str) -> bool>,
}

impl EventHandler for CommandHandler {
    fn command(&mut self, command: &str) -> EventResult {
        EventResult::consumed_if((self.action)(command))
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();

        true
    }
}

/// Says what contexts of the keymap know a view by.
pub(crate) struct KeyContextHandler {
    pub(crate) words: Prop<String>,
    pub(crate) environment: EnvironmentValues,
}

impl EventHandler for KeyContextHandler {
    fn key_context(&self) -> Option<String> {
        Some(untrack(|| self.words.get(&self.environment)))
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.words = other.words.clone();
        self.environment = other.environment.clone();

        true
    }
}

pub(crate) struct PlainShortcutsHandler {
    pub(crate) on: Prop<bool>,
    pub(crate) environment: EnvironmentValues,
}

impl EventHandler for PlainShortcutsHandler {
    fn plain_shortcuts(&self) -> Option<bool> {
        Some(untrack(|| self.on.get(&self.environment)))
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.on = other.on.clone();
        self.environment = other.environment.clone();

        true
    }
}

struct PointerHandler {
    action: Rc<dyn Fn(&PointerEvent) -> bool>,
    phase: EventPhase,
}

impl EventHandler for PointerHandler {
    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        let local = PointerEvent {
            location: relative(event.location, frame),
            ..*event
        };

        EventResult::consumed_if((self.action)(&local))
    }

    fn phase(&self) -> EventPhase {
        self.phase
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();
        self.phase = other.phase;

        true
    }
}

struct ScrollHandler {
    action: Rc<dyn Fn(&ScrollEvent) -> bool>,
    phase: EventPhase,
}

impl EventHandler for ScrollHandler {
    fn scroll(&mut self, event: &ScrollEvent, frame: Rect) -> EventResult {
        let local = ScrollEvent {
            location: relative(event.location, frame),
            ..*event
        };

        EventResult::consumed_if((self.action)(&local))
    }

    fn phase(&self) -> EventPhase {
        self.phase
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();
        self.phase = other.phase;

        true
    }
}

struct TextInputHandler {
    action: Rc<dyn Fn(&TextInputEvent) -> bool>,
    phase: EventPhase,
}

impl EventHandler for TextInputHandler {
    /// A capture handler hears what is typed into a view inside it, and is not a stop itself.
    fn focusable(&self) -> bool {
        self.phase == EventPhase::Bubble
    }

    fn accepts_text_input(&self) -> bool {
        self.phase == EventPhase::Bubble
    }

    fn phase(&self) -> EventPhase {
        self.phase
    }

    fn text_input(&mut self, event: &TextInputEvent) -> EventResult {
        EventResult::consumed_if((self.action)(event))
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();
        self.phase = other.phase;

        true
    }
}

struct PointerStyleHandler {
    style: Prop<PointerStyle>,
    environment: crate::environment::EnvironmentValues,
}

impl EventHandler for PointerStyleHandler {
    /// Read when the pointer is asked about, and not by an effect: a style that changes shows at
    /// the next event.
    fn pointer_style(&self, _location: Point) -> PointerStyle {
        untrack(|| self.style.get(&self.environment))
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.style = other.style.clone();
        self.environment = other.environment.clone();

        true
    }
}

pub(crate) struct FocusableHandler {
    pub(crate) focusable: bool,
}

impl EventHandler for FocusableHandler {
    fn focusable(&self) -> bool {
        self.focusable
    }

    fn focus_role(&self) -> FocusRole {
        if self.focusable {
            FocusRole::Plain
        } else {
            FocusRole::Blocks
        }
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.focusable = other.focusable;

        true
    }
}

pub(crate) struct WindowDragHandler {
    pub(crate) enabled: bool,
}

impl EventHandler for WindowDragHandler {
    fn covers_frame(&self) -> bool {
        self.enabled
    }

    fn drags_window(&self) -> bool {
        self.enabled
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.enabled = other.enabled;

        true
    }
}

/// What `on_press` runs.
pub(crate) type PressAction = Rc<dyn Fn(&PressEvent)>;

/// A left click inside, or Space or Enter while it has focus, while enabled.
pub(crate) struct PressHandler {
    pub(crate) action: PressAction,
    pub(crate) environment: crate::environment::EnvironmentValues,
    pub(crate) pressed: bool,
}

impl PressHandler {
    fn enabled(&self) -> bool {
        untrack(|| !self.environment.get::<DisabledKey>())
    }
}

impl EventHandler for PressHandler {
    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        if event.kind == PointerKind::Cancel {
            self.pressed = false;

            return EventResult::NONE;
        }

        if event.button != PointerButton::Left {
            return EventResult::NONE;
        }

        match event.kind {
            PointerKind::Down if self.enabled() => {
                self.pressed = true;

                EventResult {
                    consumed: true,
                    cancellable: true,
                    ..EventResult::NONE
                }
            }
            PointerKind::Up => {
                let pressed = std::mem::take(&mut self.pressed);

                if pressed && contains(frame, event.location) && self.enabled() {
                    (self.action)(&event.into());
                }

                EventResult::consumed()
            }
            _ => EventResult::NONE,
        }
    }

    fn key(&mut self, event: &KeyEvent) -> EventResult {
        let activates = matches!(event.key, Key::Space | Key::Enter);

        if event.kind != KeyKind::Down
            || !activates
            || event.modifiers != Modifiers::default()
            || !self.enabled()
        {
            return EventResult::NONE;
        }

        if !event.repeat {
            (self.action)(&event.into());
        }

        EventResult::consumed()
    }

    fn focusable(&self) -> bool {
        self.enabled()
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.action = other.action.clone();
        self.environment = other.environment.clone();

        true
    }
}

pub(crate) fn pointer_in(
    phase: EventPhase,
    action: impl FnMut(&PointerEvent) -> bool + 'static,
) -> impl ModifierFn {
    let action = callback::filter(action);

    handling(move |_| {
        handler_ref(PointerHandler {
            action: action.clone(),
            phase,
        })
    })
}

pub(crate) fn scroll_in(
    phase: EventPhase,
    action: impl FnMut(&ScrollEvent) -> bool + 'static,
) -> impl ModifierFn {
    let action = callback::filter(action);

    handling(move |_| {
        handler_ref(ScrollHandler {
            action: action.clone(),
            phase,
        })
    })
}

pub(crate) fn key_in(
    phase: EventPhase,
    action: impl FnMut(&KeyEvent) -> bool + 'static,
) -> impl ModifierFn {
    let action = callback::filter(action);

    handling(move |_| {
        handler_ref(KeyHandler {
            action: action.clone(),
            phase,
        })
    })
}

pub(crate) fn text_input_in(
    phase: EventPhase,
    action: impl FnMut(&TextInputEvent) -> bool + 'static,
) -> impl ModifierFn {
    let action = callback::filter(action);

    handling(move |_| {
        handler_ref(TextInputHandler {
            action: action.clone(),
            phase,
        })
    })
}

pub(crate) fn hovering(
    delay: Option<HoverDelay>,
    action: impl FnMut(bool) + 'static,
) -> impl ModifierFn {
    let action = callback::action_of(action);

    handling(move |_| {
        handler_ref(HoverHandler {
            action: action.clone(),
            delay,
        })
    })
}

struct FocusedShared {
    binding: Cell<Binding<bool>>,
    swapped: State<u64>,
}

pub(crate) struct FocusedNode {
    pub(crate) content: View,
    pub(crate) is_focused: Binding<bool>,
}

impl ViewNode for FocusedNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let focus = untrack(|| Ring::focus_of(context.environment()));
        let id = context.tree().insert(EventElement {
            binding: EventBinding {
                handler: handler_ref(FocusScopeHandler),
                enabled: true,
                filtered: true,
                environment: context.environment().clone(),
            },
            focus: focus
                .clone()
                .map(|focus| (focus, untrack(|| Ring::of(context.environment())))),
        });

        if focus.is_some() {
            context.bind_as(
                id,
                "ring",
                Ring::prop(),
                |element: &mut EventElement, ring| match &mut element.focus {
                    Some((_, current)) if *current != ring => {
                        *current = ring;

                        Change::Paint
                    }
                    _ => Change::None,
                },
            );
        }

        context.bind_as(
            id,
            "enabled",
            Prop::from_environment(|environment| !environment.get::<DisabledKey>()),
            |element: &mut EventElement, enabled| {
                element.binding.enabled = enabled;

                Change::None
            },
        );

        crate::view::update::watch_owned_children(context, id);

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        let shared = Rc::new(FocusedShared {
            binding: Cell::new(self.is_focused),
            swapped: State::new(0),
        });

        context.tree().keep_binding(id, "focused", shared.clone());
        follow_focus(context, id, shared);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<FocusedNode>())
        else {
            return false;
        };

        let Some(shared) = context
            .tree()
            .binding(id, "focused")
            .and_then(|shared| shared.downcast::<FocusedShared>().ok())
        else {
            return false;
        };

        let new_focus = untrack(|| Ring::focus_of(context.environment()));
        let matched = context
            .tree()
            .with_kind_mut(id, |element: &mut EventElement| {
                if element.focus.is_some() != new_focus.is_some() {
                    return false;
                }

                element.binding.environment = context.environment().clone();
                if let (Some((current_focus, _)), Some(next_focus)) =
                    (&mut element.focus, new_focus.clone())
                {
                    *current_focus = next_focus;
                }

                true
            })
            .unwrap_or(false);

        if !matched {
            return false;
        }

        let mut ok = true;

        if new_focus.is_some() {
            ok &= context.rebind::<EventElement, Ring>(id, "ring", Ring::prop());
        }
        ok &= context.rebind::<EventElement, bool>(
            id,
            "enabled",
            Prop::from_environment(|environment| !environment.get::<DisabledKey>()),
        );

        if !ok {
            return false;
        }

        shared.binding.set(self.is_focused);
        shared.swapped.set(shared.swapped.peek() + 1);

        crate::view::update::update_only_child(&self.content, &old.content, id, context)
    }
}

/// Ties `shared.binding` to whether focus is inside the element, both ways.
fn follow_focus(context: &LowerContext, id: ElementId, shared: Rc<FocusedShared>) {
    let Some(focus) = untrack(|| context.environment().get::<FocusKey>()) else {
        return;
    };
    let tree = context.tree().downgrade();
    let watch_shared = shared.clone();

    focus.watch(id, move |within| watch_shared.binding.get().set(within));

    // What the app gives focus to is scrolled to once it is laid out, as it can have been made just now.
    let reached = focus.clone();

    context.tree().register_sync(
        id,
        Rc::new(move || {
            if reached.contains_focus(id) {
                reached.reveal_focused();
            }
        }),
    );

    // The focus manager has the new focus before it says so, so the write that a change of focus
    // makes finds nothing to do here.
    let is_made = Cell::new(false);

    effect(move || {
        shared.swapped.get();

        let wanted = shared.binding.get().get();

        // The element is not in the one around it yet as this runs first. What follows focus there would take focus
        // that comes here for focus that left it: it comes with the next run, when the element is in its place.
        if !is_made.replace(true) {
            if wanted {
                shared.swapped.update(|swapped| *swapped += 1);
            }

            return;
        }

        let within = focus.contains_focus(id);

        if wanted == within {
            return;
        }

        if !wanted {
            focus.focus(None, false, false);
        } else if let Some(target) = focus.first_focusable(id) {
            focus.focus(Some(target), true, false);
        } else {
            return;
        }

        if let Some(tree) = tree.upgrade() {
            tree.invalidate_paint(id);

            if wanted {
                tree.request_sync(id);
                tree.invalidate_layout(id);
            }
        }
    });
}

/// What `on_key_press` runs for a key.
pub(crate) fn key_press(
    key: Key,
    mut action: impl FnMut() + 'static,
) -> impl FnMut(&KeyEvent) -> bool + 'static {
    move |event| {
        if event.kind != KeyKind::Down || event.key != key {
            return false;
        }

        action();

        true
    }
}

/// The modifier that gives the pointer a shape over a view. A `Text` that is given a shape keeps it, where a selectable
/// one would have its own.
pub(crate) fn pointer_styled(style: Prop<PointerStyle>) -> impl ModifierFn {
    let make = move |context: &LowerContext| {
        handler_ref(PointerStyleHandler {
            style: style.clone(),
            environment: context.environment().clone(),
        })
    };

    move |content: View| {
        if content.is_text() {
            handled_marking(content, make, mark_pointer_style_given)
        } else {
            handled(content, make)
        }
    }
}
