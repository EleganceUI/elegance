//! In-place `ViewNode::update` regression tests for text and numeric controls.

mod common;

use common::Window;
use elg_geometry::{Alignment, Size};
use elg_paint::Color;
use elg_platform::{Key, Modifiers, PointerButton, primary_modifier};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    AccessRole, AccessTree, ColorPicker, ElementId, ForEach, IntoView, KeyEvent, KeyKind,
    NumberInput, PointerKind, Prop, RangeSlider, Rectangle, ShapeExt, Slider, Stepper, TextArea,
    TextField, TextInputEvent, VStack, View, ViewExt, ZStack, build_accessibility_tree,
    window_layer,
};
use std::cell::RefCell;
use std::rc::Rc;

fn refresh(window: &mut Window) {
    window.frame();
    elg_reactive::run_lifecycle_actions();
    window.relayout();
}

fn updatable(
    version: State<u32>,
    width: f32,
    height: f32,
    make: impl Fn(u32) -> View + 'static,
) -> Window {
    let items = Prop::from_fn(move || vec![(1_u32, version.get())]);

    Window::sized(
        VStack::new().spacing(0.0).child(ForEach::new(
            items,
            |item| item.0,
            move |item| make(item.1),
        )),
        width,
        height,
    )
}

fn updatable_layered(
    version: State<u32>,
    width: f32,
    height: f32,
    make: impl Fn(u32) -> View + 'static,
) -> Window {
    let items = Prop::from_fn(move || vec![(1_u32, version.get())]);

    Window::sized(
        window_layer(
            ZStack::new()
                .alignment(Alignment::TOP_LEADING)
                .child(Rectangle.fill(Color::WHITE))
                .child(VStack::new().spacing(0.0).child(ForEach::new(
                    items,
                    |item| item.0,
                    move |item| make(item.1),
                ))),
        ),
        width,
        height,
    )
}

fn first_row(window: &Window) -> ElementId {
    let fragment = window.tree.children(window.root)[0];
    let slot = window.tree.children(fragment)[0];

    if window.tree.name(slot) == Some("Transition") {
        window.tree.children(slot)[0]
    } else {
        slot
    }
}

fn find_by_name(window: &Window, root: ElementId, target: &str) -> Option<ElementId> {
    if window.tree.name(root) == Some(target) {
        return Some(root);
    }

    for child in window.tree.children(root) {
        if let Some(found) = find_by_name(window, child, target) {
            return Some(found);
        }
    }

    None
}

fn access_of(window: &Window, width: f32, height: f32) -> AccessTree {
    build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(width, height),
        window.focus.focused(),
    )
}

fn key_down(window: &mut Window, key: Key) {
    window.events.key(KeyEvent::new(KeyKind::Down, key));
}

fn key_down_with(window: &mut Window, key: Key, modifiers: Modifiers) {
    let mut event = KeyEvent::new(KeyKind::Down, key);
    event.modifiers = modifiers;
    window.events.key(event);
}

fn type_text(window: &mut Window, text: &str) {
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
}

#[test]
fn text_field_preserves_focus_caret_undo_and_ime_across_updates() {
    let version = State::new(0_u32);
    let text = State::new(String::new());
    let submits = Rc::new(RefCell::new(Vec::<u32>::new()));
    let submits_in = submits.clone();

    let mut window = updatable(version, 260.0, 80.0, move |v| {
        let submits = submits_in.clone();

        TextField::new(if v == 0 { "First" } else { "Second" }, text)
            .on_submit(move || submits.borrow_mut().push(v))
            .into_view()
    });

    let field_id = first_row(&window);
    let editor_id = find_by_name(&window, field_id, "TextEditor").expect("TextEditor mounted");

    // Focus, type two words, move caret back 2 characters, and start an IME composition.
    window.click(20.0, 14.0);
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(field_id));

    type_text(&mut window, "hello");
    key_down(&mut window, Key::Left);
    key_down(&mut window, Key::Left);
    window.events.text_input(&TextInputEvent::Composition {
        text: "XY".to_owned(),
        cursor: 2,
    });
    refresh(&mut window);

    // Trigger a parent re-render changing placeholder and on_submit closure.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), field_id, "FieldElement kept in place");
    assert_eq!(
        find_by_name(&window, field_id, "TextEditor"),
        Some(editor_id),
        "EditorElement kept in place"
    );
    assert_eq!(window.focus.focused(), Some(field_id), "focus preserved");

    // IME preedit ("XY") is still painted alongside "hello" (5 + 2 = 7 glyphs) after update.
    let commands = window.tree.paint(window.root, 1.0).commands;
    let total_glyphs: usize = commands
        .iter()
        .find_map(|cmd| match cmd {
            Command::Clip(clip) => Some(
                clip.children
                    .iter()
                    .filter_map(|child| match child {
                        Command::Glyphs(run) => Some(run.glyphs.len()),
                        _ => None,
                    })
                    .sum(),
            ),
            _ => None,
        })
        .expect("painted editor clip");
    assert_eq!(
        total_glyphs, 7,
        "IME preedit glyphs should survive parent update"
    );

    // Committing after the update inserts at the preserved caret (between "hel" and "lo").
    type_text(&mut window, "!");
    refresh(&mut window);
    assert_eq!(text.get(), "hel!lo");

    // Undo history survived the update (primary+Z undoes "!" back to "hello").
    key_down_with(&mut window, Key::Letter('Z'), primary_modifier());
    refresh(&mut window);
    assert_eq!(text.get(), "hello");

    // Enter invokes the updated version 1 on_submit callback.
    key_down(&mut window, Key::Enter);
    assert_eq!(*submits.borrow(), vec![1]);

    // Placeholder updated in accessibility metadata.
    let access = access_of(&window, 260.0, 80.0);
    assert!(
        access.nodes.iter().any(
            |node| node.info.role == AccessRole::TextField && node.info.placeholder == "Second"
        ),
        "expected updated placeholder in {:?}",
        access.nodes
    );
}

#[test]
fn text_area_preserves_focus_and_multiline_editing_across_updates() {
    let version = State::new(0_u32);
    let text = State::new("line1".to_owned());

    let mut window = updatable(version, 260.0, 120.0, move |v| {
        TextArea::new(if v == 0 { "Notes" } else { "Updated" }, text)
            .into_view()
            .frame(240.0, 90.0)
    });

    let field_id = find_by_name(&window, window.root, "TextField").expect("TextField mounted");

    window.click(20.0, 16.0);
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(field_id));

    key_down(&mut window, Key::End);
    key_down(&mut window, Key::Enter);
    type_text(&mut window, "line2");
    refresh(&mut window);
    assert_eq!(text.get(), "line1\nline2");

    version.set(1);
    refresh(&mut window);

    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(field_id),
        "TextArea kept in place"
    );
    assert_eq!(window.focus.focused(), Some(field_id));

    type_text(&mut window, "!");
    refresh(&mut window);
    assert_eq!(text.get(), "line1\nline2!");
}

#[test]
fn slider_preserves_active_drag_and_applies_updated_range_and_callbacks() {
    let version = State::new(0_u32);
    let value = State::new(5.0_f32);
    let edits = Rc::new(RefCell::new(Vec::<(u32, bool)>::new()));
    let edits_in = edits.clone();

    let mut window = updatable(version, 220.0, 40.0, move |v| {
        let edits = edits_in.clone();
        let max = if v == 0 { 10.0 } else { 100.0 };

        Slider::new(value)
            .min(0.0)
            .max(max)
            .on_editing_changed(move |editing| edits.borrow_mut().push((v, editing)))
            .into_view()
    });

    let slider_id = first_row(&window);
    let frame = window.tree.frame(slider_id).expect("slider placed");
    let mid_y = frame.y + frame.height * 0.5;

    // Begin dragging near the middle on version 0 (range 0..=10).
    window.button(
        PointerKind::Down,
        frame.x + frame.width * 0.5,
        mid_y,
        PointerButton::Left,
        1,
    );
    assert_eq!(*edits.borrow(), vec![(0, true)]);
    assert!((value.get() - 5.0).abs() < 1.0, "v0 value: {}", value.get());

    // Update parent mid-drag to range 0..=100 and version 1 callback.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), slider_id, "SliderElement kept in place");

    // Continue active drag to the far right -> writes 100.0 in the updated range.
    window.move_to(frame.x + frame.width - 2.0, mid_y);
    assert!(
        (value.get() - 100.0).abs() < 1.0,
        "active drag should use updated range 0..=100, got {}",
        value.get()
    );

    // Release finishes the drag with the updated version 1 callback.
    window.button(
        PointerKind::Up,
        frame.x + frame.width - 2.0,
        mid_y,
        PointerButton::Left,
        1,
    );
    assert_eq!(*edits.borrow(), vec![(0, true), (1, false)]);
}

#[test]
fn range_slider_preserves_active_thumb_drag_and_applies_updated_bounds() {
    let version = State::new(0_u32);
    let range = State::new(2.0..=8.0_f32);
    let edits = Rc::new(RefCell::new(Vec::<(u32, bool)>::new()));
    let edits_in = edits.clone();

    let mut window = updatable(version, 220.0, 40.0, move |v| {
        let edits = edits_in.clone();
        let max = if v == 0 { 10.0 } else { 100.0 };

        RangeSlider::new(range)
            .min(0.0)
            .max(max)
            .on_editing_changed(move |editing| edits.borrow_mut().push((v, editing)))
            .into_view()
    });

    let slider_id = first_row(&window);
    let frame = window.tree.frame(slider_id).expect("range slider placed");
    let mid_y = frame.y + frame.height * 0.5;

    // Begin dragging the high thumb (near 80% of width).
    window.button(
        PointerKind::Down,
        frame.x + frame.width * 0.8,
        mid_y,
        PointerButton::Left,
        1,
    );
    assert_eq!(*edits.borrow(), vec![(0, true)]);

    // Update parent mid-drag to max 100.0 and version 1 callback.
    version.set(1);
    refresh(&mut window);

    assert_eq!(
        first_row(&window),
        slider_id,
        "RangeSliderElement kept in place"
    );

    // Continue active drag to the far right -> high thumb moves to 100.0.
    window.move_to(frame.x + frame.width - 2.0, mid_y);
    assert!(
        (*range.get().end() - 100.0).abs() < 1.0,
        "active high thumb drag should write into updated range 0..=100, got {:?}",
        range.get()
    );

    window.button(
        PointerKind::Up,
        frame.x + frame.width - 2.0,
        mid_y,
        PointerButton::Left,
        1,
    );
    assert_eq!(*edits.borrow(), vec![(0, true), (1, false)]);
}

#[test]
fn number_input_preserves_typed_text_and_active_scrub_across_updates() {
    // Part A: typing in progress survives parent update and adopts new step/bounds.
    let version = State::new(0_u32);
    let value = State::new(10.0_f64);

    let mut window = updatable(version, 200.0, 50.0, move |v| {
        let step = if v == 0 { 1.0 } else { 5.0 };

        NumberInput::new(value)
            .min(0.0)
            .max(100.0)
            .step(step)
            .scrubs(false)
            .into_view()
    });

    let root_id = first_row(&window);
    let field_id = find_by_name(&window, root_id, "TextField").expect("inner TextField");
    let field_frame = window.tree.frame(field_id).expect("field placed");

    // Focus the field, replace text with uncommitted "42" while focused.
    window.click(
        field_frame.x + 10.0,
        field_frame.y + field_frame.height * 0.5,
    );
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(field_id));

    key_down_with(&mut window, Key::Letter('A'), primary_modifier());
    type_text(&mut window, "42");
    refresh(&mut window);
    assert_eq!(value.get(), 10.0, "uncommitted while focused");

    // Parent updates step from 1.0 to 5.0 while user is typing.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), root_id, "NumberInput kept in place");
    assert_eq!(window.focus.focused(), Some(field_id), "focus preserved");

    // Up arrow steps from typed "42" by the updated step (5.0) -> 47.0.
    key_down(&mut window, Key::Up);
    refresh(&mut window);
    assert_eq!(value.get(), 47.0);

    // Part B: active scrub drag survives parent update and adopts new step.
    let scrub_version = State::new(0_u32);
    let scrubbed = State::new(10.0_f64);

    let mut scrub_window = updatable(scrub_version, 200.0, 50.0, move |v| {
        let step = if v == 0 { 1.0 } else { 10.0 };

        NumberInput::new(scrubbed)
            .min(0.0)
            .max(200.0)
            .step(step)
            .scrubs(true)
            .into_view()
    });

    let scrub_id = find_by_name(&scrub_window, scrub_window.root, "Scrub").expect("Scrub mounted");
    let scrub_frame = scrub_window.tree.frame(scrub_id).expect("scrub placed");
    let start_x = scrub_frame.x + 12.0;
    let mid_y = scrub_frame.y + scrub_frame.height * 0.5;

    // Press and move 8pt right (2 steps * 1.0 -> 12.0) to enter active scrubbing.
    scrub_window.button(PointerKind::Down, start_x, mid_y, PointerButton::Left, 1);
    scrub_window.move_to(start_x + 8.0, mid_y);
    assert_eq!(scrubbed.get(), 12.0);

    // Parent updates step to 10.0 mid-scrub.
    scrub_version.set(1);
    refresh(&mut scrub_window);

    assert_eq!(
        find_by_name(&scrub_window, scrub_window.root, "Scrub"),
        Some(scrub_id),
        "ScrubElement kept in place"
    );

    // Continuing drag to +12pt (3 steps * 10.0 from start_value 10.0 -> 40.0).
    scrub_window.move_to(start_x + 12.0, mid_y);
    assert_eq!(scrubbed.get(), 40.0);

    scrub_window.button(
        PointerKind::Up,
        start_x + 12.0,
        mid_y,
        PointerButton::Left,
        1,
    );
}

#[test]
fn stepper_updates_bounds_and_label_in_place_preserving_button_focus() {
    let version = State::new(0_u32);
    let value = State::new(5_i32);

    let mut window = updatable(version, 220.0, 40.0, move |v| {
        Stepper::integer(value)
            .label(if v == 0 { "Copies" } else { "Pages" })
            .min(0)
            .max(if v == 0 { 10 } else { 20 })
            .step(if v == 0 { 1 } else { 5 })
            .into_view()
    });

    let stepper_id = first_row(&window);

    // Focus an inner button of the stepper via Tab.
    key_down(&mut window, Key::Tab);
    refresh(&mut window);
    let focused_before = window.focus.focused().expect("inner button focused");

    // Update parent to new label, max, and step.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), stepper_id, "Stepper kept in place");
    assert_eq!(
        window.focus.focused(),
        Some(focused_before),
        "inner button focus preserved"
    );

    let access = access_of(&window, 220.0, 40.0);
    assert!(
        access
            .nodes
            .iter()
            .any(|node| node.info.role == AccessRole::Label && node.info.label == "Pages"),
        "expected updated label in {:?}",
        access.nodes
    );

    // Key::Up uses the updated step (5) -> 10.
    key_down(&mut window, Key::Up);
    assert_eq!(value.get(), 10);
}

#[test]
fn color_picker_keeps_popover_open_and_preserves_hex_editing_across_updates() {
    let version = State::new(0_u32);
    let color = State::new(Color::rgb(0.0, 0.0, 1.0));

    let mut window = updatable_layered(version, 500.0, 360.0, move |v| {
        ColorPicker::new(if v == 0 { "Tint" } else { "Accent" }, color).frame(200.0, 28.0)
    });
    refresh(&mut window);

    // Click the swatch on the trailing side (x = 186, y = 14) to open the popover.
    window.click(186.0, 14.0);
    refresh(&mut window);

    let hex_field_id =
        find_by_name(&window, window.root, "TextField").expect("popover Hex TextField mounted");
    let hex_frame = window.tree.frame(hex_field_id).expect("hex field placed");

    // Focus the Hex field inside the popover and type a partial (not yet valid) hex prefix.
    window.click(hex_frame.x + 10.0, hex_frame.y + hex_frame.height * 0.5);
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(hex_field_id));

    key_down_with(&mut window, Key::Letter('A'), primary_modifier());
    type_text(&mut window, "#12");
    refresh(&mut window);

    // Parent updates label while the popover is open and user is mid-typing hex.
    version.set(1);
    refresh(&mut window);

    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(hex_field_id),
        "popover stayed open with the same Hex TextField"
    );
    assert_eq!(
        window.focus.focused(),
        Some(hex_field_id),
        "Hex TextField kept focus across parent update"
    );

    let access = access_of(&window, 500.0, 360.0);
    assert!(
        access
            .nodes
            .iter()
            .any(|node| node.info.role == AccessRole::Label && node.info.label == "Accent"),
        "expected updated ColorPicker label in {:?}",
        access.nodes
    );

    // Partial "#12" was preserved: completing "3456" sets the color to #123456.
    type_text(&mut window, "3456");
    refresh(&mut window);

    let c = color.get();
    assert!(
        (c.r - 0x12 as f32 / 255.0).abs() < 0.01
            && (c.g - 0x34 as f32 / 255.0).abs() < 0.01
            && (c.b - 0x56 as f32 / 255.0).abs() < 0.01,
        "expected #123456, got {c:?}"
    );
}
