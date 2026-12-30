//! The modifiers of what a person does to a view.

use crate::controls::row_selection::{
    Behavior, Selection, SelectionOptions, make_selection, selected_with,
};
use crate::environment::environment_ext::environment_value;
use crate::events::callback;
use crate::events::drag_drop::{DraggableOptions, DropDestinationOptions, dragging, dropping};
use crate::events::drop::{DropOptions, taking_drops};
use crate::events::event_element::{
    DisabledKey, HoverDelayKey, handler_ref, handling, handling_marking,
};
use crate::events::focus_scope::{
    FocusScopeNode, FocusScopeOptions, FocusTrapOptions, FocusVisibleNode,
};
use crate::events::handlers::{
    ActivateHandler, ClickHandler, CommandHandler, FocusableHandler, FocusedNode,
    HoverBindingHandler, HoverPositionHandler, KeyContextHandler, PlainShortcutsHandler,
    WindowDragHandler, hovering, key_in, key_press, mark_in_control, pointer_in, pointer_styled,
    scroll_in, text_input_in,
};
use crate::ext::ModifierFn;
use crate::{
    ClickEvent, ClickOptions, DragEvent, DragGesture, EventHandler, EventPhase, FocusRingKey,
    FocusRingStyle, Gesture, GestureOptions, HoverDelay, IntoBinding, IntoProp, KeyEvent,
    LongPressGesture, LowerContext, MagnifyEvent, MagnifyGesture, PointerEvent, PointerStyle, Prop,
    RotateEvent, RotateGesture, ScrollEvent, TextInputEvent, TwoFingerDoubleTapGesture, View,
};
use elg_geometry::Point;
use elg_platform::Key;
use elg_reactive::Binding;

/// Clicks, the pointer, keys and gestures; the focus; drag and drop; the selection of rows; and whether a
/// view takes any of them.
#[crate::modifier_family(add_event)]
pub trait EventExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_event(self, modifier: impl ModifierFn) -> Out;

    // The pointer, the keyboard and gestures.

    /// Pointer events, with locations from the top left corner of the view. Return whether the
    /// event is consumed: a consumed press captures the pointer.
    fn on_pointer(self, action: impl FnMut(&PointerEvent) -> bool + 'static) -> Out {
        self.add_event(pointer_in(EventPhase::Bubble, action))
    }

    /// The same, heard before the handlers of the views inside this one.
    fn on_pointer_capture(self, action: impl FnMut(&PointerEvent) -> bool + 'static) -> Out {
        self.add_event(pointer_in(EventPhase::Capture, action))
    }

    /// Wheel and touch pad scrolling, with locations from the top left corner of the view.
    fn on_scroll(self, action: impl FnMut(&ScrollEvent) -> bool + 'static) -> Out {
        self.add_event(scroll_in(EventPhase::Bubble, action))
    }

    fn on_scroll_capture(self, action: impl FnMut(&ScrollEvent) -> bool + 'static) -> Out {
        self.add_event(scroll_in(EventPhase::Capture, action))
    }

    /// Key presses and releases, while the view or something inside it has focus.
    fn on_key(self, action: impl FnMut(&KeyEvent) -> bool + 'static) -> Out {
        self.add_event(key_in(EventPhase::Bubble, action))
    }

    fn on_key_capture(self, action: impl FnMut(&KeyEvent) -> bool + 'static) -> Out {
        self.add_event(key_in(EventPhase::Capture, action))
    }

    /// Runs `action` for `command`, which a key that a [`Keymap`](crate::Keymap) has for it asks for, while the view or
    /// something inside it has focus. The innermost view that does a command is the one that does it.
    fn on_command(self, command: impl Into<String>, mut action: impl FnMut() + 'static) -> Out {
        let own = command.into();

        self.on_commands(move |command| {
            let is_own = command == own;

            if is_own {
                action();
            }

            is_own
        })
    }

    /// The same for any command. Return whether it was done: if not, it goes on to what is around the view, and the key
    /// that asked for it to others.
    fn on_commands(self, action: impl FnMut(&str) -> bool + 'static) -> Out {
        let action = callback::filter(action);

        self.add_event(handling(move |_| {
            handler_ref(CommandHandler {
                action: action.clone(),
            })
        }))
    }

    /// What the [`KeyContext`](crate::KeyContext) of a binding knows the view by, with spaces between the words:
    /// `Pane right`.
    fn key_context(self, words: impl IntoProp<String>) -> Out {
        let words = words.into_prop();

        self.add_event(handling(move |context| {
            handler_ref(KeyContextHandler {
                words: words.clone(),
                environment: context.environment().clone(),
            })
        }))
    }

    /// With true, shortcuts with no modifiers work while one is in a view for text, as those of the normal mode of vim do.
    /// Elsewhere they always do, and where one types a letter is that letter. The innermost view that says so counts, and
    /// it has to be around the one with focus in the same window.
    fn plain_shortcuts(self, on: impl IntoProp<bool>) -> Out {
        let on = on.into_prop();

        self.add_event(handling(move |context| {
            handler_ref(PlainShortcutsHandler {
                on: on.clone(),
                environment: context.environment().clone(),
            })
        }))
    }

    /// Runs `action` each time `key` goes down, which it takes.
    fn on_key_press(self, key: impl Into<Key>, action: impl FnMut() + 'static) -> Out {
        self.on_key(key_press(key.into(), action))
    }

    fn on_key_press_capture(self, key: impl Into<Key>, action: impl FnMut() + 'static) -> Out {
        self.on_key_capture(key_press(key.into(), action))
    }

    /// Text typed while the view has focus. The view takes keyboard focus, and the platform's text
    /// input is on while it has it.
    fn on_text_input(self, action: impl FnMut(&TextInputEvent) -> bool + 'static) -> Out {
        self.add_event(text_input_in(EventPhase::Bubble, action))
    }

    /// The same, heard before the views inside this one, which this one does not make focusable.
    fn on_text_input_capture(self, action: impl FnMut(&TextInputEvent) -> bool + 'static) -> Out {
        self.add_event(text_input_in(EventPhase::Capture, action))
    }

    /// Runs `action` when the left button is pressed and released inside the view.
    fn on_click(self, action: impl FnMut(&ClickEvent) + 'static) -> Out {
        self.on_click_with(action, |options| options)
    }

    /// Runs `action` for the clicks that `options` say.
    fn on_click_with(
        self,
        action: impl FnMut(&ClickEvent) + 'static,
        options: impl FnOnce(ClickOptions) -> ClickOptions,
    ) -> Out {
        let options = options(ClickOptions::default());
        let action = callback::action_with(action);

        self.add_event(handling_marking(
            move |_| {
                handler_ref(ClickHandler {
                    action: action.clone(),
                    options,
                    pressed: false,
                })
            },
            mark_in_control,
        ))
    }

    /// Runs `action` on the second click, and lets the first one go on to the views outside. On a control, such as a
    /// button, the first click is the control's, and the second is not.
    fn on_double_click(self, action: impl FnMut(&ClickEvent) + 'static) -> Out {
        self.on_click_with(action, |options| options.count(2))
    }

    /// Runs `action` on a click, or on Space or Enter with focus, while the view is enabled.
    fn on_activate(self, action: impl FnMut() + 'static) -> Out {
        let action = callback::action(action);

        self.add_event(handling_marking(
            move |context: &LowerContext| {
                handler_ref(ActivateHandler {
                    action: action.clone(),
                    environment: context.environment().clone(),
                    pressed: false,
                })
            },
            mark_in_control,
        ))
    }

    /// Tells `action` whether the pointer is over the view, after the hover delay.
    fn on_hover_change(self, action: impl FnMut(bool) + 'static) -> Out {
        self.add_event(hovering(None, action))
    }

    /// Keeps `is_hovered` in step with whether the pointer is over the view, after the hover delay.
    fn hovered(self, is_hovered: impl IntoBinding<bool>) -> Out {
        let binding = is_hovered.into_binding();

        self.add_event(handling(move |_| {
            handler_ref(HoverBindingHandler {
                binding,
                hovered: false,
            })
        }))
    }

    /// Reports the pointer's local position while hovering over the view, and `None` when the
    /// pointer exits, without consuming clicks, drags, or other pointer events.
    fn on_hover_position(self, action: impl FnMut(Option<Point>) + 'static) -> Out {
        let action = callback::action_of(action);

        self.add_event(handling(move |_| {
            handler_ref(HoverPositionHandler {
                action: action.clone(),
                last_position: None,
            })
        }))
    }

    /// Runs `action` as the pointer enters the view, without the hover delay.
    fn on_pointer_enter(self, mut action: impl FnMut() + 'static) -> Out {
        self.add_event(hovering(Some(HoverDelay::default()), move |inside| {
            if inside {
                action();
            }
        }))
    }

    /// Runs `action` as the pointer leaves the view, without the hover delay.
    fn on_pointer_leave(self, mut action: impl FnMut() + 'static) -> Out {
        self.add_event(hovering(Some(HoverDelay::default()), move |inside| {
            if !inside {
                action();
            }
        }))
    }

    /// How long the pointer rests on the views inside, and the handler of this view if it is
    /// given before, for them to hear that it entered or left. Without it, they hear at once.
    fn hover_delay(self, delay: HoverDelay) -> Out {
        self.add_event(environment_value::<HoverDelayKey>(delay))
    }

    /// The same, with the delay that `delay` makes of the default: `.hover_delay(enter: 0.4)` in `elg!`.
    fn hover_delay_with(self, delay: impl FnOnce(HoverDelay) -> HoverDelay) -> Out {
        self.hover_delay(delay(HoverDelay::default()))
    }

    /// Whether the view can take keyboard focus. With false, neither can anything inside it.
    fn focusable(self, focusable: bool) -> Out {
        self.add_event(handling(move |_| {
            handler_ref(FocusableHandler { focusable })
        }))
    }

    /// Follows whether keyboard focus is inside the view: `is_focused` is set to true when it
    /// moves in and to false when it moves out, and setting it to true puts focus on the first
    /// view inside that can take it, with the focus ring, and to false takes focus away. The view
    /// is a stop of its own only when nothing inside it is. It does nothing where the window has
    /// no focus.
    fn focused(self, is_focused: Binding<bool>) -> Out {
        self.add_event(move |content| {
            View::new(FocusedNode {
                content,
                is_focused,
            })
        })
    }

    /// A view with a handler of your own, made for each mount.
    fn with_handler<H: EventHandler + 'static>(self, make: impl Fn() -> H + 'static) -> Out {
        self.add_event(handling(move |_| handler_ref(make())))
    }

    /// With true, pressing on the view moves the window.
    fn window_drag_area(self, enabled: bool) -> Out {
        self.add_event(handling(move |_| {
            handler_ref(WindowDragHandler { enabled })
        }))
    }

    /// The shape of the pointer over the view.
    fn pointer_style(self, style: impl IntoProp<PointerStyle>) -> Out {
        self.add_event(pointer_styled(style.into_prop()))
    }

    /// Recognizes `gesture` on the view: it watches the presses on it and takes one over when it
    /// recognizes it.
    fn recognize(self, gesture: impl Gesture) -> Out {
        self.recognize_with(gesture, |options| options)
    }

    /// The same, saying how the gesture competes with others for a press, which a drag or a long
    /// press may be asked and the others ignore.
    fn recognize_with(
        self,
        gesture: impl Gesture,
        options: impl FnOnce(GestureOptions) -> GestureOptions,
    ) -> Out {
        let options = options(GestureOptions::default());
        self.add_event(handling(move |_| gesture.handler(options)))
    }

    /// Runs `action` as the pointer drags over the view, from the first 4 points.
    fn on_drag(self, action: impl FnMut(&DragEvent) + 'static) -> Out {
        self.recognize(DragGesture::new().on_changed(action))
    }

    /// Runs `action` when a press on the view has been held for half a second.
    fn on_long_press(self, action: impl FnMut() + 'static) -> Out {
        self.recognize(LongPressGesture::new(action))
    }

    /// Runs `action` as a pinch over the view goes on.
    fn on_magnify(self, action: impl FnMut(&MagnifyEvent) + 'static) -> Out {
        self.recognize(MagnifyGesture::new().on_changed(action))
    }

    /// Runs `action` as a twist over the view goes on.
    fn on_rotate(self, action: impl FnMut(&RotateEvent) + 'static) -> Out {
        self.recognize(RotateGesture::new().on_changed(action))
    }

    /// Runs `action` with where the pointer is when two fingers tap twice.
    fn on_two_finger_double_tap(self, action: impl FnMut(Point) + 'static) -> Out {
        self.recognize(TwoFingerDoubleTapGesture::new(action))
    }

    /// With true, the view and what is inside it hear no presses, keys or text, and keyboard
    /// focus leaves them.
    fn disabled(self, disabled: impl IntoProp<bool>) -> Out {
        self.add_event(environment_value::<DisabledKey>(disabled))
    }

    // Focus.

    /// Marks this view subtree as a focus scope: provides a [`FocusHandle`](crate::FocusHandle) via [`FocusScopeKey`](crate::FocusScopeKey)
    /// and restores previous focus on unmount if focus is inside the scope.
    fn focus_scope(self) -> Out {
        self.focus_scope_with(|options| options)
    }

    /// Marks this view subtree as a focus scope with customized [`FocusScopeOptions`].
    fn focus_scope_with(self, options: impl FnOnce(FocusScopeOptions) -> FocusScopeOptions) -> Out {
        let options = options(FocusScopeOptions::default());

        self.add_event(move |content| View::new(FocusScopeNode { content, options }))
    }

    /// Traps Tab / Shift+Tab traversal inside this view while `active` is true, moving focus
    /// into the subtree on activation and restoring previous focus on deactivation or dismissal.
    fn focus_trap(self, active: impl IntoProp<bool>) -> Out {
        self.focus_trap_with(active, |options| options)
    }

    /// Traps Tab / Shift+Tab traversal inside this view while `active` is true, with customized
    /// [`FocusTrapOptions`].
    fn focus_trap_with(
        self,
        active: impl IntoProp<bool>,
        options: impl FnOnce(FocusTrapOptions) -> FocusTrapOptions,
    ) -> Out {
        let trap_options = options(FocusTrapOptions::default());
        let options = FocusScopeOptions {
            trap: active.into_prop(),
            auto_focus: trap_options.auto_focus,
            restore_focus: trap_options.restore_focus,
            handle: trap_options.handle,
        };

        self.add_event(move |content| View::new(FocusScopeNode { content, options }))
    }

    /// Tracks whether keyboard focus is inside this view and should show a focus ring (true for
    /// Tab or programmatic keyboard focus, false for pointer clicks or when unfocused).
    fn focus_visible(self, is_visible: impl IntoBinding<bool>) -> Out {
        let is_visible = is_visible.into_binding();

        self.add_event(move |content| {
            View::new(FocusVisibleNode {
                content,
                is_visible,
            })
        })
    }

    /// Overrides focus ring styling for this view and its descendants, merging any set fields
    /// over the outer [`FocusRingStyle`].
    fn focus_ring(self, style: impl IntoProp<FocusRingStyle>) -> Out {
        let style = style.into_prop();

        self.add_event(environment_value::<FocusRingKey>(Prop::from_environment(
            move |environment| {
                environment
                    .get::<FocusRingKey>()
                    .merged_with(style.get(environment))
            },
        )))
    }

    /// Overrides focus ring styling with customized [`FocusRingStyle`] builder options:
    /// `.focus_ring(color: ..., width: ..., offset: ..., corner_radius: ...)` in `elg!`.
    fn focus_ring_with(self, style: impl FnOnce(FocusRingStyle) -> FocusRingStyle) -> Out {
        self.focus_ring(style(FocusRingStyle::default()))
    }

    // Drag and drop, and selection.

    /// Makes the view draggable with a cloneable `payload` value. A scroll view that it comes from, or can be dropped in,
    /// scrolls while the drag is near its edge.
    fn draggable<T: Clone + 'static>(self, payload: T) -> Out {
        self.draggable_with(payload, |options| options)
    }

    /// Makes the view draggable with `payload` and the options that `options` sets on the defaults:
    /// `.draggable(item_id, preview: || ..., dragging: is_dragging)` in `elg!`.
    fn draggable_with<T: Clone + 'static>(
        self,
        payload: T,
        options: impl FnOnce(DraggableOptions) -> DraggableOptions,
    ) -> Out {
        self.draggable_from_with(move || payload.clone(), options)
    }

    /// Makes the view draggable with a payload produced lazily when the drag starts.
    fn draggable_from<T: 'static>(self, payload: impl Fn() -> T + 'static) -> Out {
        self.draggable_from_with(payload, |options| options)
    }

    /// Makes the view draggable with a lazy payload and the options that `options` sets on the
    /// defaults.
    fn draggable_from_with<T: 'static>(
        self,
        payload: impl Fn() -> T + 'static,
        options: impl FnOnce(DraggableOptions) -> DraggableOptions,
    ) -> Out {
        self.add_event(dragging(payload, options(DraggableOptions::default())))
    }

    /// Accepts in-app drags carrying a payload of type `T`. `on_drop` receives the payload and
    /// the local drop location in this view's drawn frame, returning whether the drop was accepted.
    fn drop_destination<T: 'static>(self, on_drop: impl FnMut(T, Point) -> bool + 'static) -> Out {
        self.drop_destination_with(on_drop, |options| options)
    }

    /// Accepts in-app drags carrying a payload of type `T`, with the options that `options` sets
    /// on the defaults: `.drop_destination(|id: usize, at| ..., is_targeted: hovered)` in `elg!`.
    fn drop_destination_with<T: 'static>(
        self,
        on_drop: impl FnMut(T, Point) -> bool + 'static,
        options: impl FnOnce(DropDestinationOptions<T>) -> DropDestinationOptions<T>,
    ) -> Out {
        self.add_event(dropping(
            on_drop,
            options(DropDestinationOptions::default()),
        ))
    }

    /// Takes drops configured on [`DropOptions`]: written `.on_drop(is_targeted: hovering, files: ..)`
    /// in `elg!`.
    fn on_drop_with(self, options: impl FnOnce(DropOptions) -> DropOptions) -> Out {
        self.on_drop(options(DropOptions::default()))
    }

    /// Takes what is dragged from outside the app and dropped on the view: the innermost view under
    /// the pointer that takes that kind of drop gets it, unless it is disabled. Throws a usage
    /// error when `options` takes neither files nor text.
    ///
    /// Use `eleganceui::files::read_file` to read dropped file paths across desktop and web.
    fn on_drop(self, options: DropOptions) -> Out {
        self.add_event(taking_drops(options))
    }

    /// Puts the selection in `selection`, by the keys of the `ForEach`: with an `Option<K>` one row
    /// can be selected, with a `BTreeSet<K>` any number, by Ctrl or Cmd with a click, by Shift with
    /// a click, and by Ctrl or Cmd with A. Put it on the stack that holds the `ForEach`, which is
    /// one stop of Tab; its other children are not rows. The rows are drawn by `row_style`.
    fn selection<S: Selection>(self, selection: S) -> Out {
        self.add_event(move |content| make_selection(content, selection, Behavior::default(), None))
    }

    /// The same, with the options that `options` makes: `on_activate` is called with the key of the
    /// row that Enter or a double click activates, one click where it `activates_on_click`, `wraps` has the
    /// arrows go on at the other end, `row_style` overrides the row style, and `controller` connects the
    /// list to a text field that drives it while keeping focus.
    fn selection_with<S: Selection>(
        self,
        selection: S,
        options: impl FnOnce(SelectionOptions<S::Key>) -> SelectionOptions<S::Key>,
    ) -> Out {
        let options = options(SelectionOptions::default());

        self.add_event(selected_with(selection, options))
    }
}
