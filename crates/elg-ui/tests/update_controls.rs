//! In-place `ViewNode::update` regression tests for text and numeric controls.

mod common;

use common::Window;
use elg_geometry::{Alignment, Size};
use elg_paint::Color;
use elg_platform::{Key, Modifiers, PointerButton, primary_modifier};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    AccessRole, AccessTree, Button, Checkbox, ColorPicker, ComboBox, DisclosureGroup, ElementId,
    ForEach, IntoView, KeyEvent, KeyKind, Link, NumberInput, Picker, PointerKind, Progress, Prop,
    RangeSlider, Rectangle, SelectionExt, Separator, ShapeExt, Slider, Stepper, Tab, TabView,
    Table, TableColumn, TableWidth, Text, TextArea, TextField, TextInputEvent, TextSelection,
    Toggle, VStack, View, ViewExt, ZStack, build_accessibility_tree, window_layer,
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
fn text_field_and_text_area_update_read_only_selection_max_length_and_filter_in_place() {
    let version = State::new(0_u32);
    let text = State::new("ab".to_owned());
    let sel_a = State::new(TextSelection::caret(2));
    let sel_b = State::new(TextSelection::range(0, 2));

    let mut window = updatable(version, 260.0, 80.0, move |v| {
        let mut field = TextField::new("Code", text)
            .read_only(v == 1)
            .selection(if v < 2 { sel_a } else { sel_b })
            .max_length(if v < 2 { 4usize } else { 6usize });

        if v == 0 {
            field = field.on_input_filter(|edit| {
                let digits: String = edit
                    .replacement
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect();

                (!digits.is_empty() || edit.replacement.is_empty()).then_some(digits)
            });
        } else if v >= 2 {
            field = field.on_input_filter(|edit| Some(edit.replacement.to_ascii_uppercase()));
        }

        field.into_view()
    });

    let field_id = first_row(&window);
    let editor_id = find_by_name(&window, field_id, "TextEditor").expect("TextEditor mounted");

    window.click(100.0, 14.0);
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(field_id));

    // Version 0: digits-only filter + max_length 4.
    type_text(&mut window, "x1y2z3");
    refresh(&mut window);
    assert_eq!(text.get(), "ab12");
    assert_eq!(sel_a.get(), TextSelection::caret(4));

    // Version 1: read_only = true in place; focus and element IDs preserved, typing blocked.
    version.set(1);
    refresh(&mut window);
    assert_eq!(first_row(&window), field_id);
    assert_eq!(
        find_by_name(&window, field_id, "TextEditor"),
        Some(editor_id)
    );
    assert_eq!(window.focus.focused(), Some(field_id));
    assert!(!window.focus.accepts_text_input());

    type_text(&mut window, "9");
    refresh(&mut window);
    assert_eq!(text.get(), "ab12");

    // Version 2: read_only = false, selection switches to sel_b (0..2), max_length 6, uppercase filter.
    version.set(2);
    refresh(&mut window);
    assert_eq!(first_row(&window), field_id);
    assert_eq!(
        find_by_name(&window, field_id, "TextEditor"),
        Some(editor_id)
    );
    assert_eq!(window.focus.focused(), Some(field_id));
    assert!(window.focus.accepts_text_input());

    // Replaces 0..2 ("ab") with uppercase "cd" -> "CD12", and sel_b updates to caret(2).
    type_text(&mut window, "cd");
    refresh(&mut window);
    assert_eq!(text.get(), "CD12");
    assert_eq!(sel_b.get(), TextSelection::caret(2));

    // TextArea updates read_only, max_length, and on_input_filter in place too.
    let area_version = State::new(0_u32);
    let area_text = State::new(String::new());
    let mut area_window = updatable(area_version, 260.0, 120.0, move |v| {
        TextArea::new("Notes", area_text)
            .read_only(v == 1)
            .max_length(if v == 0 { 3usize } else { 5usize })
            .on_input_filter(move |edit| {
                if v == 0 {
                    Some(edit.replacement.to_ascii_lowercase())
                } else {
                    Some(edit.replacement.to_ascii_uppercase())
                }
            })
            .into_view()
            .frame(240.0, 90.0)
    });

    let area_id = find_by_name(&area_window, area_window.root, "TextField").expect("TextArea");
    area_window.click(20.0, 16.0);
    refresh(&mut area_window);
    type_text(&mut area_window, "ABCD");
    refresh(&mut area_window);
    assert_eq!(area_text.get(), "abc");

    area_version.set(1);
    refresh(&mut area_window);
    assert_eq!(
        find_by_name(&area_window, area_window.root, "TextField"),
        Some(area_id)
    );
    type_text(&mut area_window, "Z");
    refresh(&mut area_window);
    assert_eq!(area_text.get(), "abc");

    area_version.set(2);
    refresh(&mut area_window);
    assert_eq!(
        find_by_name(&area_window, area_window.root, "TextField"),
        Some(area_id)
    );
    type_text(&mut area_window, "xyz");
    refresh(&mut area_window);
    assert_eq!(area_text.get(), "abcXY");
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

#[test]
fn button_and_link_preserve_active_press_and_swap_action_and_label() {
    let version = State::new(0_u32);
    let fired = Rc::new(RefCell::new(Vec::<(&'static str, u32)>::new()));
    let fired_in = fired.clone();

    let mut window = updatable(version, 220.0, 120.0, move |v| {
        let fired_btn = fired_in.clone();
        let fired_link = fired_in.clone();

        VStack::new()
            .spacing(8.0)
            .child(Button::new(format!("Btn {v}"), move || {
                fired_btn.borrow_mut().push(("button", v));
            }))
            .child(Link::new(format!("Link {v}"), move || {
                fired_link.borrow_mut().push(("link", v));
            }))
            .into_view()
    });

    let btn_id = find_by_name(&window, window.root, "Button").expect("Button mounted");
    let link_id = find_by_name(&window, window.root, "Link").expect("Link mounted");
    let btn_frame = window.tree.frame(btn_id).expect("button placed");

    // Start pressing Button on version 0, update to version 1 before releasing.
    window.button(
        PointerKind::Down,
        btn_frame.x + 10.0,
        btn_frame.y + btn_frame.height * 0.5,
        PointerButton::Left,
        1,
    );
    version.set(1);
    refresh(&mut window);

    assert_eq!(find_by_name(&window, window.root, "Button"), Some(btn_id));
    assert_eq!(find_by_name(&window, window.root, "Link"), Some(link_id));

    window.button(
        PointerKind::Up,
        btn_frame.x + 10.0,
        btn_frame.y + btn_frame.height * 0.5,
        PointerButton::Left,
        1,
    );
    assert_eq!(*fired.borrow(), vec![("button", 1)]);

    // Start pressing Link on version 1, update to version 2 before releasing.
    let link_frame = window.tree.frame(link_id).expect("link placed");
    window.button(
        PointerKind::Down,
        link_frame.x + 10.0,
        link_frame.y + link_frame.height * 0.5,
        PointerButton::Left,
        1,
    );
    version.set(2);
    refresh(&mut window);

    assert_eq!(find_by_name(&window, window.root, "Link"), Some(link_id));

    window.button(
        PointerKind::Up,
        link_frame.x + 10.0,
        link_frame.y + link_frame.height * 0.5,
        PointerButton::Left,
        1,
    );
    assert_eq!(*fired.borrow(), vec![("button", 1), ("link", 2)]);

    let access = access_of(&window, 220.0, 120.0);
    assert!(access.nodes.iter().any(|n| n.info.label == "Btn 2"));
    assert!(access.nodes.iter().any(|n| n.info.label == "Link 2"));
}

#[test]
fn checkbox_and_toggle_preserve_focus_and_update_binding_and_label_in_place() {
    let version = State::new(0_u32);
    let checked_a = State::new(false);
    let checked_b = State::new(false);
    let on_a = State::new(false);
    let on_b = State::new(false);

    let mut window = updatable(version, 240.0, 120.0, move |v| {
        let checked = if v == 0 { checked_a } else { checked_b };
        let on = if v == 0 { on_a } else { on_b };

        VStack::new()
            .spacing(8.0)
            .child(Checkbox::new(format!("Check {v}"), checked))
            .child(Toggle::new(format!("Toggle {v}"), on))
            .into_view()
    });

    let check_id = find_by_name(&window, window.root, "Checkbox").expect("Checkbox mounted");
    let toggle_id = find_by_name(&window, window.root, "Toggle").expect("Toggle mounted");

    // Focus Checkbox via Tab, update parent to swap binding to checked_b.
    key_down(&mut window, Key::Tab);
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(check_id));

    version.set(1);
    refresh(&mut window);

    assert_eq!(
        find_by_name(&window, window.root, "Checkbox"),
        Some(check_id)
    );
    assert_eq!(
        find_by_name(&window, window.root, "Toggle"),
        Some(toggle_id)
    );
    assert_eq!(
        window.focus.focused(),
        Some(check_id),
        "Checkbox focus preserved"
    );

    // Enter flips checked_b, leaving checked_a untouched.
    key_down(&mut window, Key::Enter);
    refresh(&mut window);
    assert!(!checked_a.get());
    assert!(checked_b.get());

    // Tab to Toggle, update parent again, Enter flips on_b.
    key_down(&mut window, Key::Tab);
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(toggle_id));

    version.set(2);
    refresh(&mut window);
    assert_eq!(
        window.focus.focused(),
        Some(toggle_id),
        "Toggle focus preserved"
    );

    key_down(&mut window, Key::Enter);
    refresh(&mut window);
    assert!(!on_a.get());
    assert!(on_b.get());

    let access = access_of(&window, 240.0, 120.0);
    assert!(access.nodes.iter().any(|n| n.info.label == "Check 2"));
    assert!(access.nodes.iter().any(|n| n.info.label == "Toggle 2"));
}

#[test]
fn disclosure_group_preserves_uncontrolled_expansion_and_content_state_across_updates() {
    let version = State::new(0_u32);
    let note = State::new(String::new());

    let mut window = updatable(version, 260.0, 180.0, move |v| {
        DisclosureGroup::uncontrolled(if v == 0 { "Details" } else { "More Details" })
            .content(TextField::new("Note", note))
            .into_view()
    });

    let group_id = first_row(&window);

    // Click header to expand uncontrolled disclosure group.
    window.click(40.0, 12.0);
    refresh(&mut window);

    let field_id = find_by_name(&window, window.root, "TextField").expect("content mounted");
    let field_frame = window.tree.frame(field_id).expect("field placed");

    window.click(
        field_frame.x + 10.0,
        field_frame.y + field_frame.height * 0.5,
    );
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(field_id));

    type_text(&mut window, "abc");
    refresh(&mut window);
    assert_eq!(note.get(), "abc");

    // Update parent label while expanded and editing inside content.
    version.set(1);
    refresh(&mut window);

    assert_eq!(
        first_row(&window),
        group_id,
        "DisclosureGroup kept in place"
    );
    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(field_id),
        "expanded content stayed mounted in place"
    );
    assert_eq!(window.focus.focused(), Some(field_id), "focus preserved");

    type_text(&mut window, "!");
    refresh(&mut window);
    assert_eq!(note.get(), "abc!");

    let access = access_of(&window, 260.0, 180.0);
    assert!(access.nodes.iter().any(|n| n.info.label == "More Details"));
}

#[test]
fn separator_and_progress_update_in_place_keeping_element_ids() {
    let version = State::new(0_u32);

    let mut window = updatable(version, 220.0, 100.0, |v| {
        VStack::new()
            .spacing(8.0)
            .child(
                Separator::horizontal()
                    .thickness(if v == 0 { 1.0 } else { 4.0 })
                    .color(if v == 0 {
                        Color::rgb(1.0, 0.0, 0.0)
                    } else {
                        Color::rgb(0.0, 0.0, 1.0)
                    }),
            )
            .child(Progress::new(if v == 0 { 0.25_f32 } else { 0.75_f32 }))
            .into_view()
    });

    let stack_id = first_row(&window);
    let children_before = window.tree.children(stack_id);
    let sep_id = children_before[0];
    let prog_id = children_before[1];
    let sep_height_before = window.tree.frame(sep_id).expect("separator placed").height;

    version.set(1);
    refresh(&mut window);

    let children_after = window.tree.children(stack_id);
    assert_eq!(children_after[0], sep_id, "Separator kept in place");
    assert_eq!(children_after[1], prog_id, "Progress kept in place");

    let sep_height_after = window.tree.frame(sep_id).expect("separator placed").height;
    assert!(
        sep_height_after > sep_height_before + 2.0,
        "expected separator thickness to grow from {sep_height_before} to ~4.0, got {sep_height_after}"
    );
}

#[test]
fn picker_preserves_focus_and_swaps_binding_when_labels_match() {
    let version = State::new(0_u32);
    let choice_a = State::new(0_i32);
    let choice_b = State::new(0_i32);

    let mut window = updatable(version, 240.0, 60.0, move |v| {
        let choice = if v == 0 { choice_a } else { choice_b };

        Picker::new(choice, [(0, "Low"), (1, "High")]).into_view()
    });

    let picker_id = first_row(&window);

    // Tab twice to focus the "High" segment button.
    key_down(&mut window, Key::Tab);
    key_down(&mut window, Key::Tab);
    refresh(&mut window);
    let focused_before = window.focus.focused().expect("segment focused");

    // Swap binding from choice_a to choice_b with identical labels.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), picker_id, "Picker kept in place");
    assert_eq!(
        window.focus.focused(),
        Some(focused_before),
        "segment focus preserved"
    );

    // Activating the focused "High" segment writes 1 to choice_b.
    key_down(&mut window, Key::Enter);
    refresh(&mut window);
    assert_eq!(choice_a.get(), 0);
    assert_eq!(choice_b.get(), 1);
}

#[test]
fn combo_box_keeps_dropdown_open_and_preserves_field_focus_while_updating_options() {
    let version = State::new(0_u32);
    let value = State::new(String::new());

    let mut window = updatable_layered(version, 400.0, 320.0, move |v| {
        let options = if v == 0 {
            ["Alpha", "Beta", "Gamma"]
        } else {
            ["Alpha", "Beryl", "Gamma"]
        };

        ComboBox::new("Pick", value, options).frame(240.0, 30.0)
    });
    refresh(&mut window);

    // Updating options while closed must not spuriously open the dropdown.
    version.set(1);
    refresh(&mut window);
    let closed_access = access_of(&window, 400.0, 320.0);
    assert!(
        !closed_access.nodes.iter().any(|n| n.info.label == "Beryl"),
        "dropdown must stay closed when options update"
    );

    // Reset to v0, focus field, open dropdown with Down, highlight index 1 ("Beta").
    version.set(0);
    refresh(&mut window);
    let field_id = find_by_name(&window, window.root, "TextField").expect("ComboBox TextField");
    key_down(&mut window, Key::Tab);
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(field_id));

    key_down(&mut window, Key::Down);
    refresh(&mut window);
    key_down(&mut window, Key::Down);
    refresh(&mut window);

    // Update options while dropdown is open -> "Beryl" replaces "Beta" at index 1.
    version.set(1);
    refresh(&mut window);

    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(field_id),
        "ComboBox TextField kept in place"
    );
    assert_eq!(window.focus.focused(), Some(field_id), "focus preserved");

    let open_access = access_of(&window, 400.0, 320.0);
    assert!(
        open_access.nodes.iter().any(|n| n.info.label == "Beryl"),
        "open dropdown should show updated option"
    );

    // Enter selects preserved highlighted index 1 -> "Beryl".
    key_down(&mut window, Key::Enter);
    refresh(&mut window);
    assert_eq!(value.get(), "Beryl");
}

#[test]
fn tab_view_preserves_active_tab_content_state_and_updates_labels_in_place() {
    let version = State::new(0_u32);
    let selected = State::new(0_i32);
    let text = State::new(String::new());

    let mut window = updatable(version, 320.0, 200.0, move |v| {
        TabView::new(selected)
            .tabs([
                Tab::new(0, if v == 0 { "First" } else { "Primary" })
                    .content(TextField::new(if v == 0 { "Old" } else { "New" }, text))
                    .into_view(),
                Tab::new(1, "Second")
                    .content(Text::new("Other"))
                    .into_view(),
            ])
            .into_view()
    });

    let tabs_id = first_row(&window);
    let field_id = find_by_name(&window, window.root, "TextField").expect("active tab TextField");
    let field_frame = window.tree.frame(field_id).expect("field placed");

    window.click(
        field_frame.x + 10.0,
        field_frame.y + field_frame.height * 0.5,
    );
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(field_id));

    type_text(&mut window, "hello");
    refresh(&mut window);

    // Update parent tab label and active tab content prop.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), tabs_id, "TabView kept in place");
    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(field_id),
        "active tab content updated in place"
    );
    assert_eq!(window.focus.focused(), Some(field_id), "focus preserved");

    type_text(&mut window, "!");
    refresh(&mut window);
    assert_eq!(text.get(), "hello!");

    let access = access_of(&window, 320.0, 200.0);
    assert!(access.nodes.iter().any(|n| n.info.label == "Primary"));
}

#[test]
fn row_selection_preserves_focus_cursor_and_rows_while_updating_binding_and_activate() {
    let version = State::new(0_u32);
    let selected = State::new(None::<u32>);
    let activated = Rc::new(RefCell::new(Vec::<(u32, u32)>::new()));
    let activated_in = activated.clone();

    let mut window = updatable(version, 220.0, 160.0, move |v| {
        let activated = activated_in.clone();

        VStack::new()
            .spacing(2.0)
            .child(ForEach::new(
                vec![1_u32, 2, 3],
                |id| *id,
                move |id| Text::new(format!("Item {id} v{v}")),
            ))
            .into_view()
            .selection_with(selected, move |options| {
                options.on_activate(move |key| activated.borrow_mut().push((v, *key)))
            })
    });

    let list_id = find_by_name(&window, window.root, "ListBox").expect("ListBox mounted");

    // Focus list, move down twice to select item 2.
    key_down(&mut window, Key::Tab);
    key_down(&mut window, Key::Down);
    key_down(&mut window, Key::Down);
    refresh(&mut window);

    assert_eq!(window.focus.focused(), Some(list_id));
    assert_eq!(selected.get(), Some(2));

    // Update parent version (new activate callback and row text).
    version.set(1);
    refresh(&mut window);

    assert_eq!(find_by_name(&window, window.root, "ListBox"), Some(list_id));
    assert_eq!(
        window.focus.focused(),
        Some(list_id),
        "ListBox focus preserved"
    );
    assert_eq!(selected.get(), Some(2));

    // Pressing Enter activates item 2 with the updated version 1 callback.
    key_down(&mut window, Key::Enter);
    assert_eq!(*activated.borrow(), vec![(1, 2)]);

    let access = access_of(&window, 220.0, 160.0);
    assert!(access.nodes.iter().any(|n| n.info.label == "Item 2 v1"));
}

#[test]
fn table_preserves_uncontrolled_sort_and_column_resize_across_updates() {
    #[derive(Clone, PartialEq)]
    struct Row {
        id: u32,
        name: &'static str,
    }

    let version = State::new(0_u32);
    let rows = vec![
        Row {
            id: 1,
            name: "Bravo",
        },
        Row {
            id: 2,
            name: "Alpha",
        },
        Row {
            id: 3,
            name: "Charlie",
        },
    ];

    let mut window = updatable(version, 420.0, 220.0, move |v| {
        Table::new(rows.clone(), |r| r.id)
            .column(
                TableColumn::new(if v == 0 { "Name" } else { "Full Name" }, |r: &Row| {
                    Text::new(r.name)
                })
                .width(TableWidth::Fixed(140.0))
                .sort_by(|a, b| a.name.cmp(b.name)),
            )
            .column(TableColumn::new("ID", |r: &Row| {
                Text::new(format!("{}", r.id))
            }))
            .into_view()
            .frame(400.0, 200.0)
    });
    refresh(&mut window);

    let scroll_id = find_by_name(&window, window.root, "ScrollView").expect("Table ScrollView");
    let header_btn_id = find_by_name(&window, window.root, "Button").expect("header sort button");
    let header_frame = window
        .tree
        .frame(header_btn_id)
        .expect("header button placed");

    // Click column 0 header to sort ascending by Name.
    window.click(
        header_frame.x + header_frame.width * 0.5,
        header_frame.y + header_frame.height * 0.5,
    );
    refresh(&mut window);

    let access_sorted = access_of(&window, 420.0, 220.0);
    assert!(
        access_sorted
            .nodes
            .iter()
            .any(|n| n.info.label.contains('▲')),
        "expected ascending sort indicator"
    );

    // Drag column 0's trailing resize grip (immediately right of header button) right by +40pt.
    let grip_x = header_frame.max_x() + 3.0;
    let grip_y = header_frame.y + header_frame.height * 0.5;
    window.button(PointerKind::Down, grip_x, grip_y, PointerButton::Left, 1);
    window.move_to(grip_x + 40.0, grip_y);
    window.button(
        PointerKind::Up,
        grip_x + 40.0,
        grip_y,
        PointerButton::Left,
        1,
    );
    refresh(&mut window);

    let width_after_resize = window
        .tree
        .frame(header_btn_id)
        .expect("header button placed")
        .width;
    assert!(
        width_after_resize > 160.0,
        "expected resized column width > 160, got {width_after_resize}"
    );

    // Update parent column title -> Table must preserve uncontrolled sort, resize width, and ScrollView.
    version.set(1);
    refresh(&mut window);

    assert_eq!(
        find_by_name(&window, window.root, "ScrollView"),
        Some(scroll_id),
        "Table ScrollView kept in place"
    );
    assert_eq!(
        find_by_name(&window, window.root, "Button"),
        Some(header_btn_id),
        "Table header button kept in place"
    );

    let width_after_update = window
        .tree
        .frame(header_btn_id)
        .expect("header button placed")
        .width;
    assert!(
        (width_after_update - width_after_resize).abs() < 1.0,
        "resized width should persist across update: before {width_after_resize}, after {width_after_update}"
    );

    let access_after = access_of(&window, 420.0, 220.0);
    assert!(
        access_after
            .nodes
            .iter()
            .any(|n| n.info.label.contains("Full Name") && n.info.label.contains('▲')),
        "updated title and uncontrolled sort indicator should persist: {:?}",
        access_after
            .nodes
            .iter()
            .map(|n| &n.info.label)
            .collect::<Vec<_>>()
    );
}
