//! Focus primitives for overlays and custom controls: focus traps, focus scopes, focus
//! visibility, themeable focus ring tokens, programmatic traversal, and accessibility integration.

mod common;

use common::{Window, test_fonts};
use elg_geometry::{Alignment, Point, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, Modifiers};
use elg_reactive::{State, flush_effects};
use elg_render::display::{Command, RectCommand};
use elg_ui::{
    AccessRole, AccessibilityAction, AccessibilityActionKind, AccessibilityExt, Button,
    EnvironmentExt, EventExt, FocusHandle, FocusRingStyle, FocusScopeKey, FocusVisibleKey,
    FontsKey, HStack, If, IntoView, LayoutExt, Prop, Rectangle, Shape, ShapeExt, StyleExt,
    TextField, TextInputEvent, Theme, ThemeKey, TokenSet, VStack, View, ZStack,
    build_accessibility_tree, perform_access_request, when, window_layer,
};
use std::cell::RefCell;
use std::rc::Rc;

fn layered(view: impl IntoView) -> Window {
    let mut window = Window::sized(
        window_layer(
            ZStack::new()
                .alignment(Alignment::TOP_LEADING)
                .child(Rectangle.fill(Color::WHITE))
                .child(view)
                .environment::<ThemeKey>(Theme::classic())
                .environment::<FontsKey>(Some(test_fonts())),
        ),
        400.0,
        300.0,
    );

    step(&mut window);

    window
}

fn step(window: &mut Window) {
    for _ in 0..2 {
        window.frame();
        window.relayout();
        window.changed();
    }
}

fn key(window: &mut Window, key: Key) {
    window.press(key);
    step(window);
}

fn shift_tab(window: &mut Window) {
    window.press_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    step(window);
}

fn typed(window: &mut Window, text: &str) {
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
    step(window);
}

fn button(label: &'static str, said: State<String>) -> View {
    Button::new(label, move || said.update(|said| said.push_str(label))).into_view()
}

fn activate_focused(window: &mut Window, said: State<String>) -> String {
    said.set(String::new());
    key(window, Key::Space);

    said.peek()
}

fn collect_rects(commands: &[Command], offset: Point, out: &mut Vec<RectCommand>) {
    for command in commands {
        match command {
            Command::Rect(rect) => {
                let mut rect = rect.clone();

                rect.rect = rect.rect.translated(offset.x, offset.y);
                out.push(rect);
            }
            Command::Clip(clip) => collect_rects(&clip.children, offset, out),
            Command::Scroll(scroll) => {
                let moved = Point::new(offset.x - scroll.offset.x, offset.y - scroll.offset.y);

                collect_rects(&scroll.children, moved, out);
            }
            Command::Layer(layer) => collect_rects(&layer.children, offset, out),
            _ => {}
        }
    }
}

fn drawn_rects(window: &Window) -> Vec<RectCommand> {
    let list = window.tree.paint(window.root, 1.0);
    let mut out = Vec::new();

    collect_rects(&list.commands, Point::default(), &mut out);

    out
}

fn color_near(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() < 1e-3
        && (a.g - b.g).abs() < 1e-3
        && (a.b - b.b).abs() < 1e-3
        && (a.a - b.a).abs() < 1e-3
}

// ---------------------------------------------------------------------------
// Focus trapping & restoration for custom modals and overlays
// ---------------------------------------------------------------------------

#[test]
fn a_custom_modal_with_focus_trap_traps_tab_and_restores_focus_on_dismissal() {
    let said = State::new(String::new());
    let open = State::new(false);
    let query = State::new(String::new());

    let modal = VStack::new()
        .child(TextField::new("Search", query))
        .child(button("run", said))
        .child(button("cancel", said))
        .into_view()
        .on_key_press(Key::Escape, move || open.set(false))
        .focus_scope_with(|o| o.trap(true));

    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(
            VStack::new()
                .child(button("outside_a", said))
                .child(Button::new("open_modal", move || open.set(true)))
                .child(button("outside_b", said)),
        )
        .child(If::new(open, modal));

    let mut window = layered(view);

    // Tab to the trigger button and open with Enter (keyboard navigation active).
    key(&mut window, Key::Tab);
    key(&mut window, Key::Tab);

    let trigger = window.focus.focused().expect("trigger focused");

    assert!(window.focus.focus_visible());

    key(&mut window, Key::Enter);

    assert!(open.peek());
    assert!(window.focus.active_trap().is_some());

    // Auto-focused the TextField inside the custom modal.
    typed(&mut window, "cmd");
    assert_eq!(query.peek(), "cmd");

    // Tab cycles strictly within the modal: field -> run -> cancel -> field.
    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "run");

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "cancel");

    // Tab wraps back to the TextField (which selects all on Tab focus, so typing replaces it).
    key(&mut window, Key::Tab);
    typed(&mut window, "next");
    assert_eq!(query.peek(), "next");

    // Shift+Tab wraps back to cancel (never escapes to outside_a / outside_b).
    shift_tab(&mut window);
    assert_eq!(activate_focused(&mut window, said), "cancel");

    // Pressing Escape closes the modal and restores focus + ring visibility to the trigger button.
    key(&mut window, Key::Escape);

    assert!(!open.peek());
    assert_eq!(window.focus.active_trap(), None);
    assert_eq!(window.focus.focused(), Some(trigger));
    assert!(window.focus.focus_visible());
}

#[test]
fn pointer_opened_modal_with_buttons_keeps_ring_hidden_until_tab_and_restores_without_ring() {
    let said = State::new(String::new());
    let open = State::new(false);

    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(Button::new("Trigger", move || open.set(true)))
        .child(If::new(
            open,
            VStack::new()
                .child(button("one", said))
                .child(button("two", said))
                .into_view()
                .on_key_press(Key::Escape, move || open.set(false))
                .focus_scope_with(|o| o.trap(true)),
        ));

    let mut window = layered(view);
    let trigger = window.focus.order(window.root)[0];
    let frame = window.tree.frame(trigger).expect("trigger placed");

    window.click(frame.x + 5.0, frame.y + 5.0);
    step(&mut window);

    assert!(open.peek());
    assert!(!window.focus.focus_visible());
    // Background trigger no longer has focus while the modal is open.
    assert_eq!(window.focus.focused(), None);

    // Tab enters the modal and wraps inside it.
    for expected in ["one", "two", "one"] {
        key(&mut window, Key::Tab);
        assert!(window.focus.focus_visible());
        assert_eq!(activate_focused(&mut window, said), expected);
    }

    shift_tab(&mut window);
    assert_eq!(activate_focused(&mut window, said), "two");

    // Dismissing restores focus to the trigger with its original non-visible pointer state.
    key(&mut window, Key::Escape);

    assert!(!open.peek());
    assert_eq!(window.focus.focused(), Some(trigger));
    assert!(!window.focus.focus_visible());
}

#[test]
fn child_explicit_focused_binding_wins_over_trap_auto_focus_and_still_restores_outside() {
    let outside = State::new(String::new());
    let first = State::new(String::new());
    let second = State::new(String::new());
    let open = State::new(false);
    let wanted = State::new(true);

    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(TextField::new("Outside", outside))
        .child(If::new(
            open,
            VStack::new()
                .child(TextField::new("First", first))
                .child(TextField::new("Second", second).focused(wanted.binding()))
                .into_view()
                .focus_scope_with(|o| o.trap(true)),
        ));

    let mut window = layered(view);

    key(&mut window, Key::Tab);
    typed(&mut window, "a");

    open.set(true);
    step(&mut window);
    typed(&mut window, "b");

    assert_eq!(first.peek(), "");
    assert_eq!(second.peek(), "b");

    open.set(false);
    step(&mut window);
    typed(&mut window, "c");

    assert_eq!(outside.peek(), "ac");
}

#[test]
fn reactive_focus_trap_toggles_trapping_and_restores_focus_repeatedly() {
    let said = State::new(String::new());
    let trapped = State::new(false);

    let view = VStack::new().child(button("outside", said)).child(
        VStack::new()
            .child(button("panel_a", said))
            .child(button("panel_b", said))
            .into_view()
            .focus_scope_with(|o| o.trap(trapped)),
    );

    let mut window = layered(view);

    // Initially inactive: Tab visits all three buttons.
    for expected in ["outside", "panel_a", "panel_b", "outside"] {
        key(&mut window, Key::Tab);
        assert_eq!(activate_focused(&mut window, said), expected);
    }

    let outside_id = window.focus.focused().expect("outside focused");

    // Activate trap: focus moves inside and Tab stays in panel_a / panel_b.
    trapped.set(true);
    step(&mut window);

    assert_eq!(activate_focused(&mut window, said), "panel_a");

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "panel_b");

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "panel_a");

    // Deactivate trap: focus returns to outside and Tab traverses everything again.
    trapped.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), Some(outside_id));

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "panel_a");

    // Re-activating saves the new focus and restores it again when deactivated.
    key(&mut window, Key::Tab);
    key(&mut window, Key::Tab);
    assert_eq!(window.focus.focused(), Some(outside_id));

    trapped.set(true);
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "panel_a");

    trapped.set(false);
    step(&mut window);
    assert_eq!(window.focus.focused(), Some(outside_id));
}

#[test]
fn nested_focus_traps_stack_and_restore_in_order() {
    let said = State::new(String::new());
    let drawer_open = State::new(false);
    let confirm_open = State::new(false);

    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(button("main", said))
        .child(If::new(
            drawer_open,
            ZStack::new()
                .child(
                    VStack::new()
                        .child(button("edit", said))
                        .child(button("delete", said)),
                )
                .child(If::new(
                    confirm_open,
                    VStack::new()
                        .child(button("yes", said))
                        .child(button("no", said))
                        .into_view()
                        .focus_scope_with(|o| o.trap(true)),
                ))
                .into_view()
                .focus_scope_with(|o| o.trap(true)),
        ));

    let mut window = layered(view);

    key(&mut window, Key::Tab);
    let main_btn = window.focus.focused().expect("main focused");

    // Open drawer.
    drawer_open.set(true);
    step(&mut window);

    assert_eq!(activate_focused(&mut window, said), "edit");

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "delete");

    let delete_btn = window.focus.focused().expect("delete focused");

    // Open confirmation trap inside drawer.
    confirm_open.set(true);
    step(&mut window);

    assert_eq!(activate_focused(&mut window, said), "yes");

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "no");

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "yes");

    // Close inner trap: restores focus to delete_btn inside drawer, and drawer still traps Tab.
    confirm_open.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), Some(delete_btn));

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "edit");

    // Close drawer: restores focus to main_btn.
    drawer_open.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), Some(main_btn));
}

#[test]
fn an_empty_focus_trap_prevents_tab_from_escaping_to_background() {
    let said = State::new(String::new());
    let open = State::new(false);

    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(button("behind", said))
        .child(If::new(
            open,
            Rectangle
                .fill(Color::WHITE)
                .frame(100.0, 100.0)
                .focus_scope_with(|o| o.trap(true)),
        ));

    let mut window = layered(view);

    key(&mut window, Key::Tab);
    let behind = window.focus.focused().expect("behind focused");

    open.set(true);
    step(&mut window);

    assert_eq!(window.focus.focused(), None);

    key(&mut window, Key::Tab);
    assert_eq!(
        window.focus.focused(),
        None,
        "Tab must not escape empty trap"
    );

    shift_tab(&mut window);
    assert_eq!(
        window.focus.focused(),
        None,
        "Shift+Tab must not escape empty trap"
    );

    open.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), Some(behind));
}

#[test]
fn focus_trap_options_and_hidden_traps_behave_cleanly() {
    let said = State::new(String::new());
    let open = State::new(false);

    // auto_focus(false) and restore_focus(false).
    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(button("outside", said))
        .child(If::new(
            open,
            VStack::new()
                .child(button("inside_a", said))
                .child(button("inside_b", said))
                .into_view()
                .focus_scope_with(|o| o.trap(true).auto_focus(false).restore_focus(false)),
        ));

    let mut window = layered(view);

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "outside");

    open.set(true);
    step(&mut window);

    // Cleared background focus without auto-focusing inside_a.
    assert_eq!(window.focus.focused(), None);

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "inside_a");

    open.set(false);
    step(&mut window);

    // restore_focus(false): does not jump back to outside.
    assert_eq!(window.focus.focused(), None);

    // A hidden focus trap (via `when(false, ...)`) does not trap Tab.
    let shown = State::new(false);
    let mut window = layered(
        ZStack::new()
            .alignment(Alignment::TOP_LEADING)
            .child(button("bg", said))
            .child(when(
                shown,
                button("hidden_trap", said).focus_scope_with(|o| o.trap(true)),
            )),
    );

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "bg");
}

#[test]
fn non_trapping_focus_scope_restores_focus_only_when_it_held_focus() {
    let said = State::new(String::new());
    let open = State::new(false);

    let view = VStack::new()
        .child(button("outside_a", said))
        .child(button("outside_b", said))
        .child(If::new(open, button("inside", said).focus_scope()));

    let mut window = layered(view);

    key(&mut window, Key::Tab);
    let outside_a = window.focus.focused().expect("outside_a focused");

    // Open non-trapping scope: Tab is NOT trapped and focus stays on outside_a.
    open.set(true);
    step(&mut window);

    assert_eq!(window.focus.focused(), Some(outside_a));

    // Move focus to outside_b (never entering scope) and close: focus stays on outside_b.
    key(&mut window, Key::Tab);
    let outside_b = window.focus.focused().expect("outside_b focused");

    open.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), Some(outside_b));

    // Reopen, Tab into inside, and close: focus restores to outside_b.
    open.set(true);
    step(&mut window);

    key(&mut window, Key::Tab);
    assert_eq!(activate_focused(&mut window, said), "inside");

    open.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), Some(outside_b));
}

// ---------------------------------------------------------------------------
// Keyboard vs. pointer focus visibility (`focus_visible`)
// ---------------------------------------------------------------------------

#[test]
fn focus_visible_distinguishes_pointer_clicks_from_keyboard_navigation() {
    let focused_a = State::new(false);
    let visible_a = State::new(false);
    let focused_b = State::new(false);
    let visible_b = State::new(false);
    let env_visible_reads = Rc::new(RefCell::new(Vec::new()));

    let reads = env_visible_reads.clone();
    let custom_a = Rectangle
        .fill(Prop::from_environment(move |env| {
            let v = env.get::<FocusVisibleKey>();

            reads.borrow_mut().push(v);

            if v {
                ShapeStyle::Color(Color::rgb(1.0, 0.0, 0.0))
            } else {
                ShapeStyle::Color(Color::rgb(0.0, 0.0, 1.0))
            }
        }))
        .frame(40.0, 40.0)
        .focusable(true)
        .focused(focused_a.binding())
        .focus_visible(visible_a);

    let custom_b = Rectangle
        .fill(Color::rgb(0.0, 1.0, 0.0))
        .frame(40.0, 40.0)
        .focusable(true)
        .focused(focused_b.binding())
        .focus_visible(visible_b);

    let mut window = layered(HStack::new().spacing(10.0).child(custom_a).child(custom_b));

    // Clicking custom_a focuses it WITHOUT keyboard focus visibility.
    window.click(20.0, 20.0);
    step(&mut window);

    assert!(focused_a.peek());
    assert!(
        !visible_a.peek(),
        "pointer click must not set focus_visible"
    );
    assert!(!window.focus.focus_visible());
    assert_eq!(env_visible_reads.borrow().last(), Some(&false));

    // Programmatically enabling focus visibility transitions false -> true on same element.
    assert!(window.focus.set_focus_visible(true));
    step(&mut window);

    assert!(focused_a.peek());
    assert!(visible_a.peek());
    assert!(window.focus.focus_visible());
    assert_eq!(env_visible_reads.borrow().last(), Some(&true));

    // Clicking custom_a again transitions focus_visible true -> false while keeping focus.
    window.click(20.0, 20.0);
    step(&mut window);

    assert!(focused_a.peek());
    assert!(!visible_a.peek());
    assert!(!window.focus.focus_visible());
    assert_eq!(env_visible_reads.borrow().last(), Some(&false));

    // Pressing Tab moves focus to custom_b WITH focus_visible = true.
    key(&mut window, Key::Tab);

    assert!(!focused_a.peek());
    assert!(!visible_a.peek());
    assert!(focused_b.peek());
    assert!(visible_b.peek());
    assert!(window.focus.focus_visible());
    assert_eq!(env_visible_reads.borrow().last(), Some(&true));

    // Pressing Tab again wraps to custom_a with focus_visible = true.
    key(&mut window, Key::Tab);

    assert!(focused_a.peek());
    assert!(visible_a.peek());
    assert!(!focused_b.peek());
    assert!(!visible_b.peek());

    // Clearing focus turns focus_visible off.
    window.focus.clear();
    step(&mut window);

    assert!(!focused_a.peek());
    assert!(!visible_a.peek());
    assert!(!window.focus.focus_visible());
    assert_eq!(env_visible_reads.borrow().last(), Some(&false));
}

// ---------------------------------------------------------------------------
// Themeable focus ring tokens (color, width, offset, corner radius)
// ---------------------------------------------------------------------------

#[test]
fn focus_ring_tokens_customize_color_width_offset_and_corner_radius() {
    let custom_color = Color::rgb(0.9, 0.2, 0.4);
    let set = TokenSet::new()
        .colour("classic.focus_ring.color", custom_color)
        .length("classic.focus_ring.width", 4.0)
        .length("classic.focus_ring.gap", 5.0)
        .length("classic.focus_ring.radius_base", 12.0);

    let view = Rectangle
        .fill(Color::WHITE)
        .frame(20.0, 20.0)
        .padding(10.0)
        .focusable(true)
        .padding(50.0)
        .tokens(set);

    let mut window = layered(view);

    key(&mut window, Key::Tab);

    let rings: Vec<_> = drawn_rects(&window)
        .into_iter()
        .filter(|rect| rect.border_width == 4.0 && color_near(rect.border, custom_color))
        .collect();

    assert_eq!(rings.len(), 1, "{rings:?}");

    let ring = &rings[0];
    let reach = 5.0 + 4.0;

    // Inner view is 40x40 at (50, 50); ring outsets by gap + width = 9.0.
    assert_eq!(
        ring.rect,
        Rect::new(
            50.0 - reach,
            50.0 - reach,
            40.0 + 2.0 * reach,
            40.0 + 2.0 * reach
        )
    );
    assert_eq!(ring.radii.top_left, 12.0 + reach);
}

#[test]
fn focus_ring_modifier_overrides_and_merges_partially_and_can_disable_ring() {
    let outer_color = Color::rgb(0.1, 0.8, 0.3);
    let resolved = Rc::new(RefCell::new(None));
    let resolved_capture = resolved.clone();

    // Outer sets color + width; inner overrides only offset + explicit corner_radius.
    let inner = Rectangle
        .fill(Prop::from_environment(move |env| {
            *resolved_capture.borrow_mut() = Some(env.focus_ring());
            ShapeStyle::Color(Color::rgb(0.5, 0.5, 0.5))
        }))
        .frame(80.0, 40.0)
        .focusable(true)
        .focus_ring_with(|r| r.offset(1.0).corner_radius(14.0))
        .padding(50.0)
        .focus_ring_with(move |r| r.color(outer_color).width(3.0));

    let mut window = layered(inner);

    key(&mut window, Key::Tab);

    let tokens = resolved.borrow().expect("resolved tokens");

    assert!(color_near(tokens.color, outer_color));
    assert_eq!(tokens.width, 3.0);
    assert_eq!(tokens.offset, 1.0);
    assert_eq!(tokens.corner_radius, 14.0);

    let rings: Vec<_> = drawn_rects(&window)
        .into_iter()
        .filter(|rect| rect.border_width == 3.0 && color_near(rect.border, outer_color))
        .collect();

    assert_eq!(rings.len(), 1, "{rings:?}");
    // Explicit corner_radius applies even on a square Rectangle.
    assert_eq!(rings[0].radii.top_left, 14.0);
    assert_eq!(rings[0].rect, Rect::new(46.0, 46.0, 88.0, 48.0));

    // FocusRingStyle::none() disables automatic ring painting while preserving focus_visible.
    let visible = State::new(false);
    let mut suppressed = layered(
        Rectangle
            .fill(Color::rgb(0.5, 0.5, 0.5))
            .frame(80.0, 40.0)
            .focusable(true)
            .focus_visible(visible)
            .focus_ring(FocusRingStyle::none())
            .padding(50.0),
    );

    key(&mut suppressed, Key::Tab);

    assert!(visible.peek());

    let any_ring = drawn_rects(&suppressed)
        .into_iter()
        .any(|rect| rect.border_width > 0.0);

    assert!(!any_ring, "FocusRingStyle::none() must not draw a ring");
}

#[test]
fn text_field_focus_ring_respects_custom_focus_ring_color() {
    let custom_color = Color::rgb(0.85, 0.15, 0.7);
    let text = State::new(String::new());
    let view = TextField::new("Name", text)
        .frame(120.0, 32.0)
        .padding(40.0)
        .focus_ring_with(move |r| r.color(custom_color));

    let mut window = layered(view);

    key(&mut window, Key::Tab);

    let colored_rings: Vec<_> = drawn_rects(&window)
        .into_iter()
        .filter(|rect| rect.border_width == 2.0 && color_near(rect.border, custom_color))
        .collect();

    assert_eq!(colored_rings.len(), 1, "{colored_rings:?}");
}

// ---------------------------------------------------------------------------
// Programmatic traversal helpers (`FocusManager` and `FocusHandle`)
// ---------------------------------------------------------------------------

#[test]
fn programmatic_focus_traversal_and_handle_scope_restoration() {
    let said = State::new(String::new());
    let scope_handle = FocusHandle::new();
    let env_handle = Rc::new(RefCell::new(None::<FocusHandle>));
    let env_handle_capture = env_handle.clone();

    let scope_content = VStack::new()
        .child(button("s1", said))
        .child(
            button("s2", said).background(Prop::from_environment(move |env| {
                *env_handle_capture.borrow_mut() = FocusHandle::from_environment(env);
                ShapeStyle::Color(Color::CLEAR)
            })),
        )
        .into_view()
        .focus_scope_with({
            let handle = scope_handle.clone();
            move |o| o.handle(handle)
        });

    let view = VStack::new()
        .child(button("outer_1", said))
        .child(scope_content)
        .child(button("outer_2", said));

    let mut window = layered(view);

    assert!(scope_handle.is_attached());
    assert!(env_handle.borrow().is_some());

    // Window-level FocusManager programmatic traversal forward and backward.
    assert!(window.focus.focus_next());
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "outer_1");
    assert!(window.focus.focus_visible());

    let saved_outer = window.focus.save();

    assert!(window.focus.focus_next());
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s1");

    assert!(window.focus.focus_previous());
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "outer_1");

    // Scope-level traversal via FocusHandle stays inside the scope.
    assert!(scope_handle.focus_first());
    step(&mut window);
    assert!(scope_handle.contains_focus());
    assert!(scope_handle.focus_visible());
    assert_eq!(activate_focused(&mut window, said), "s1");

    assert!(scope_handle.focus_next());
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s2");

    assert!(scope_handle.focus_next());
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s1");

    assert!(scope_handle.focus_last());
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s2");

    // Enclosing handle read from FocusScopeKey matches scope_handle.
    let inner_handle = env_handle.borrow().clone().expect("FocusScopeKey present");

    assert_eq!(inner_handle.scope(), scope_handle.scope());
    assert!(inner_handle.focus_previous());
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s1");

    // Save and restore through FocusHandle and FocusManager.
    let saved_s1 = scope_handle.save().expect("saved s1");

    assert!(window.focus.restore(&saved_outer));
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "outer_1");
    assert!(!scope_handle.contains_focus());

    assert!(scope_handle.restore_saved());
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s1");
    assert!(scope_handle.contains_focus());

    assert!(scope_handle.restore(&saved_outer));
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "outer_1");

    // FocusManager::focus_next_in / focus_previous_in / focus_first / focus_last on explicit scope.
    let scope_id = scope_handle.scope().expect("scope id");

    assert!(window.focus.focus_last(scope_id));
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s2");

    assert!(window.focus.focus_previous_in(scope_id));
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s1");

    assert!(window.focus.focus_next_in(scope_id));
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s2");

    assert!(window.focus.restore(&saved_s1));
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "s1");

    assert!(scope_handle.clear());
    step(&mut window);
    assert_eq!(window.focus.focused(), None);

    // Ensure FocusScopeKey is publicly usable directly.
    let _ = FocusScopeKey;
}

// ---------------------------------------------------------------------------
// Accessibility integration
// ---------------------------------------------------------------------------

#[test]
fn accessibility_tree_tracks_trapped_and_restored_focus_and_focus_action_sets_focus_visible() {
    let open = State::new(false);
    let visible = State::new(false);

    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(
            Button::new("Open Dialog", move || open.set(true))
                .into_view()
                .focus_visible(visible),
        )
        .child(If::new(
            open,
            VStack::new()
                .child(Button::new("Confirm", move || open.set(false)))
                .child(Button::new("Cancel", move || open.set(false)))
                .into_view()
                .accessibility_role(AccessRole::Group)
                .accessibility_label("Confirm Action")
                .focus_scope_with(|o| o.trap(true)),
        ));

    let mut window = layered(view);
    let size = Size::new(400.0, 300.0);

    // Focus the trigger button via an accessibility Focus request: sets focus_visible = true.
    let access_before = build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        size,
        window.focus.focused(),
    );
    let trigger_node = access_before
        .nodes
        .iter()
        .find(|node| node.info.label == "Open Dialog")
        .expect("trigger node")
        .id;

    assert!(perform_access_request(
        &window.tree,
        window.root,
        &window.focus,
        &access_before,
        trigger_node,
        &AccessibilityAction::new(AccessibilityActionKind::Focus),
    ));
    flush_effects();
    step(&mut window);

    assert!(visible.peek());
    assert!(window.focus.focus_visible());

    // Open the custom modal dialog.
    open.set(true);
    step(&mut window);

    let access_open = build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        size,
        window.focus.focused(),
    );
    let dialog_node = access_open
        .nodes
        .iter()
        .find(|node| node.info.role == AccessRole::Group && node.info.label == "Confirm Action")
        .expect("dialog node");
    let confirm_node = access_open
        .nodes
        .iter()
        .find(|node| node.info.label == "Confirm")
        .expect("confirm node");

    assert!(dialog_node.children.contains(&confirm_node.id));
    assert_eq!(access_open.focus, confirm_node.id);

    // Dismiss the dialog and verify accessibility focus is restored to Open Dialog.
    open.set(false);
    step(&mut window);

    let access_after = build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        size,
        window.focus.focused(),
    );

    assert_eq!(access_after.focus, trigger_node);
    assert!(visible.peek());
}

#[test]
fn focus_scope_and_focus_visible_survive_in_place_reconciliation() {
    let label = State::new("First");
    let trapped = State::new(true);
    let visible = State::new(false);
    let handle = FocusHandle::new();

    // Updating a sibling prop triggers in-place reconciliation through FocusScopeNode and FocusVisibleNode.
    let view = VStack::new().child(
        Shape::rounded_rectangle(6.0)
            .fill(Color::rgb(0.0, 0.0, 1.0))
            .frame(60.0, 30.0)
            .focusable(true)
            .focus_visible(visible)
            .focus_scope_with({
                let handle = handle.clone();
                move |o| o.trap(trapped).handle(handle)
            })
            .accessibility_label(Prop::from_fn(move || label.get().to_owned())),
    );

    let mut window = layered(view);

    key(&mut window, Key::Tab);
    assert!(visible.peek());
    assert!(handle.contains_focus());

    label.set("Updated");
    step(&mut window);

    assert!(visible.peek());
    assert!(handle.contains_focus());
    assert!(handle.is_attached());
}

#[test]
fn a_scope_that_does_not_trap_yet_leaves_focus_where_it_is() {
    let said = State::new(String::new());
    let traps = State::new(false);
    let shown = State::new(false);
    let view = VStack::new().child(button("outside", said)).child(when(
        shown,
        button("inside", said).focus_scope_with(|o| o.trap(traps)),
    ));
    let mut window = layered(view);

    key(&mut window, Key::Tab);
    shown.set(true);
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "outside");

    // It goes in as the scope starts to trap, and back as that is over.
    traps.set(true);
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "inside");
    traps.set(false);
    step(&mut window);
    assert_eq!(activate_focused(&mut window, said), "outside");
}
