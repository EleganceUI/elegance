//! The handlers that views are given with modifiers, and the modifiers.

use crate::environment_ext::EnvironmentExt;
use crate::event_element::{DisabledKey, HoverDelayKey, handled, handler_ref};
use crate::events::{
    EventHandler, EventPhase, EventResult, FocusRole, HoverDelay, KeyEvent, KeyKind, PointerEvent,
    PointerStyle, ScrollEvent, TextInputEvent,
};
use crate::prop::{IntoProp, Prop};
use crate::view::{IntoView, LowerContext, View};
use elg_geometry::{Point, Rect};
use elg_platform::Key;
use elg_reactive::untrack;
use std::rc::Rc;

/// Where `location` is from the top left corner of `frame`.
fn relative(location: Point, frame: Rect) -> Point {
    Point::new(location.x - frame.x, location.y - frame.y)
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
}

struct FocusableHandler {
    focusable: bool,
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
}

struct WindowDragHandler {
    enabled: bool,
}

impl EventHandler for WindowDragHandler {
    fn covers_frame(&self) -> bool {
        self.enabled
    }

    fn drags_window(&self) -> bool {
        self.enabled
    }
}

/// The modifiers that give a view handlers of events. Each puts one handler around the view, so
/// the one that is added later is outside the one added earlier, and hears an event only when the
/// earlier one did not consume it.
pub trait EventExt: IntoView + Sized {
    /// Pointer events, with locations from the top left corner of the view. Return whether the
    /// event is consumed: a consumed press captures the pointer.
    fn on_pointer(self, action: impl Fn(&PointerEvent) -> bool + 'static) -> View {
        pointer_in(self, EventPhase::Bubble, action)
    }

    /// The same, heard before the handlers of the views inside this one.
    fn on_pointer_capture(self, action: impl Fn(&PointerEvent) -> bool + 'static) -> View {
        pointer_in(self, EventPhase::Capture, action)
    }

    /// Wheel and touch pad scrolling, with locations from the top left corner of the view.
    fn on_scroll(self, action: impl Fn(&ScrollEvent) -> bool + 'static) -> View {
        scroll_in(self, EventPhase::Bubble, action)
    }

    fn on_scroll_capture(self, action: impl Fn(&ScrollEvent) -> bool + 'static) -> View {
        scroll_in(self, EventPhase::Capture, action)
    }

    /// Key presses and releases, while the view or something inside it has focus.
    fn on_key(self, action: impl Fn(&KeyEvent) -> bool + 'static) -> View {
        key_in(self, EventPhase::Bubble, action)
    }

    fn on_key_capture(self, action: impl Fn(&KeyEvent) -> bool + 'static) -> View {
        key_in(self, EventPhase::Capture, action)
    }

    /// Runs `action` each time `key` goes down, which it takes.
    fn on_key_press(self, key: Key, action: impl Fn() + 'static) -> View {
        self.on_key(key_press(key, action))
    }

    fn on_key_press_capture(self, key: Key, action: impl Fn() + 'static) -> View {
        self.on_key_capture(key_press(key, action))
    }

    /// Text typed while the view has focus. The view takes keyboard focus, and the platform's text
    /// input is on while it has it.
    fn on_text_input(self, action: impl Fn(&TextInputEvent) -> bool + 'static) -> View {
        text_input_in(self, EventPhase::Bubble, action)
    }

    /// The same, heard before the views inside this one, which this one does not make focusable.
    fn on_text_input_capture(self, action: impl Fn(&TextInputEvent) -> bool + 'static) -> View {
        text_input_in(self, EventPhase::Capture, action)
    }

    /// Tells `action` whether the pointer is over the view, after the hover delay.
    fn on_hover_change(self, action: impl Fn(bool) + 'static) -> View {
        hovering(self, None, action)
    }

    /// Runs `action` as the pointer enters the view, without the hover delay.
    fn on_pointer_enter(self, action: impl Fn() + 'static) -> View {
        hovering(self, Some(HoverDelay::default()), move |inside| {
            if inside {
                action();
            }
        })
    }

    /// Runs `action` as the pointer leaves the view, without the hover delay.
    fn on_pointer_leave(self, action: impl Fn() + 'static) -> View {
        hovering(self, Some(HoverDelay::default()), move |inside| {
            if !inside {
                action();
            }
        })
    }

    /// How long the pointer rests on the views inside, and the handler of this view if it is
    /// given before, for them to hear that it entered or left. Without it, they hear at once.
    fn hover_delay(self, delay: HoverDelay) -> View {
        self.environment::<HoverDelayKey>(delay)
    }

    /// Whether the view can take keyboard focus. With false, neither can anything inside it.
    fn focusable(self, focusable: bool) -> View {
        handled(self, move |_| handler_ref(FocusableHandler { focusable }))
    }

    /// With true, pressing on the view moves the window.
    fn window_drag_area(self, enabled: bool) -> View {
        handled(self, move |_| handler_ref(WindowDragHandler { enabled }))
    }

    /// The shape of the pointer over the view.
    fn pointer_style(self, style: impl IntoProp<PointerStyle>) -> View {
        let style = style.into_prop();

        handled(self, move |context: &LowerContext| {
            handler_ref(PointerStyleHandler {
                style: style.clone(),
                environment: context.environment().clone(),
            })
        })
    }

    /// With true, the view and what is inside it hear no presses, keys or text, and keyboard
    /// focus leaves them.
    fn disabled(self, disabled: impl IntoProp<bool>) -> View {
        self.environment::<DisabledKey>(disabled)
    }
}

fn pointer_in(
    view: impl IntoView,
    phase: EventPhase,
    action: impl Fn(&PointerEvent) -> bool + 'static,
) -> View {
    let action: Rc<dyn Fn(&PointerEvent) -> bool> = Rc::new(action);

    handled(view, move |_| {
        handler_ref(PointerHandler {
            action: action.clone(),
            phase,
        })
    })
}

fn scroll_in(
    view: impl IntoView,
    phase: EventPhase,
    action: impl Fn(&ScrollEvent) -> bool + 'static,
) -> View {
    let action: Rc<dyn Fn(&ScrollEvent) -> bool> = Rc::new(action);

    handled(view, move |_| {
        handler_ref(ScrollHandler {
            action: action.clone(),
            phase,
        })
    })
}

fn key_in(
    view: impl IntoView,
    phase: EventPhase,
    action: impl Fn(&KeyEvent) -> bool + 'static,
) -> View {
    let action: Rc<dyn Fn(&KeyEvent) -> bool> = Rc::new(action);

    handled(view, move |_| {
        handler_ref(KeyHandler {
            action: action.clone(),
            phase,
        })
    })
}

fn text_input_in(
    view: impl IntoView,
    phase: EventPhase,
    action: impl Fn(&TextInputEvent) -> bool + 'static,
) -> View {
    let action: Rc<dyn Fn(&TextInputEvent) -> bool> = Rc::new(action);

    handled(view, move |_| {
        handler_ref(TextInputHandler {
            action: action.clone(),
            phase,
        })
    })
}

fn hovering(
    view: impl IntoView,
    delay: Option<HoverDelay>,
    action: impl Fn(bool) + 'static,
) -> View {
    let action: Rc<dyn Fn(bool)> = Rc::new(action);

    handled(view, move |_| {
        handler_ref(HoverHandler {
            action: action.clone(),
            delay,
        })
    })
}

/// What `on_key_press` runs for a key.
fn key_press(key: Key, action: impl Fn() + 'static) -> impl Fn(&KeyEvent) -> bool + 'static {
    move |event| {
        if event.kind != KeyKind::Down || event.key != key {
            return false;
        }

        action();

        true
    }
}

impl<V: IntoView> EventExt for V {}
