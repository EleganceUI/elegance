//! Selecting in a `Text` with the pointer: what is selected, how it is shown, what it leaves alone.

mod common;

use common::{Window, square};
use elg_display::Command;
use elg_geometry::{HorizontalAlignment, Point, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, Modifiers, PointerButton};
use elg_reactive::State;
use elg_ui::{
    DragGesture, EventExt, KeyEvent, KeyKind, PointerKind, PointerStyle, Text, TextAlignment,
    VStack, ViewExt,
};
use std::cell::Cell;
use std::rc::Rc;

const SAMPLE: &str = "Hello world";

fn selectable(content: &str) -> Text {
    Text::new(content).selectable(true)
}

/// The highlights painted in the window: the rectangles filled with a colour that is not opaque.
fn highlights(window: &Window) -> Vec<(Rect, Color)> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => match rect.fill {
                ShapeStyle::Color(color) if color.a < 0.99 && color.a > 0.0 => {
                    Some((rect.rect, color))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn copied(window: &Window) -> Option<String> {
    window.focus.selection().copy_text()
}

/// Presses at `from`, moves to `to` and releases there.
fn drag(window: &mut Window, from: (f32, f32), to: (f32, f32)) {
    window.move_to(from.0, from.1);
    window.down(from.0, from.1);
    window.move_to(to.0, to.1);
    window.up(to.0, to.1);
}

fn press_count(window: &mut Window, x: f32, y: f32, count: u32, modifiers: Modifiers) {
    window.move_to(x, y);
    window.events.pointer_button(
        PointerKind::Down,
        Point::new(x, y),
        PointerButton::Left,
        count,
        modifiers,
    );
    window.events.pointer_button(
        PointerKind::Up,
        Point::new(x, y),
        PointerButton::Left,
        count,
        modifiers,
    );
}

#[test]
fn dragging_across_a_selectable_text_selects_what_the_pointer_went_over() {
    let mut window = Window::fill(selectable(SAMPLE));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    let text = copied(&window).expect("something is selected");

    assert!(text.starts_with("He"), "{text:?}");
    assert!(text.len() >= 3 && text.len() < SAMPLE.len(), "{text:?}");
    assert_eq!(highlights(&window).len(), 1);
}

#[test]
fn what_is_selected_is_shown_over_the_whole_height_of_its_lines() {
    let mut window = Window::fill(selectable(SAMPLE));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    let shown = highlights(&window);
    let (rect, color) = shown[0];

    assert_eq!(copied(&window).as_deref(), Some("Hell"));
    assert!(
        (rect.x - 0.0).abs() < 0.01 && (rect.width - 27.315).abs() < 0.01,
        "{rect:?}"
    );
    assert!(
        (rect.y - 0.0).abs() < 0.01 && (rect.height - 20.43).abs() < 0.01,
        "{rect:?}"
    );

    // The tint of the environment, at the opacity of selections.
    assert!((color.a - 0.35).abs() < 0.001, "{color:?}");
}

#[test]
fn a_selection_can_run_backwards_and_past_the_text_in_any_direction() {
    let mut window = Window::fill(selectable(SAMPLE));

    // The end goes far below and to the right of the text: the last position.
    drag(&mut window, (30.0, 5.0), (300.0, 400.0));
    assert_eq!(copied(&window).as_deref(), Some("o world"));

    // Backwards, above and to the left of the text: the first.
    drag(&mut window, (30.0, 5.0), (-50.0, -50.0));
    assert_eq!(copied(&window).as_deref(), Some("Hell"));

    // Moving back to where it began leaves nothing selected, and nothing is shown.
    drag(&mut window, (30.0, 5.0), (30.0, 5.0));
    assert_eq!(copied(&window), None);
    assert!(highlights(&window).is_empty());
}

#[test]
fn a_double_press_selects_a_word_and_a_triple_press_a_paragraph() {
    let mut window = Window::fill(selectable("one two\nthree four"));
    let none = Modifiers::default();

    press_count(&mut window, 40.0, 5.0, 2, none);
    assert_eq!(copied(&window).as_deref(), Some("two"));

    press_count(&mut window, 40.0, 5.0, 3, none);
    assert_eq!(copied(&window).as_deref(), Some("one two"));

    // The paragraph ends at the line break, and starts after one.
    press_count(&mut window, 40.0, 25.0, 3, none);
    assert_eq!(copied(&window).as_deref(), Some("three four"));
}

#[test]
fn a_press_with_shift_keeps_the_anchor_of_the_selected_text() {
    let mut window = Window::fill(selectable(SAMPLE));
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    drag(&mut window, (30.0, 5.0), (30.0, 5.0));
    press_count(&mut window, 70.0, 5.0, 1, shift);

    assert_eq!(copied(&window).as_deref(), Some("o worl"));

    // Without Shift, it starts again.
    press_count(&mut window, 70.0, 5.0, 1, Modifiers::default());
    assert_eq!(copied(&window), None);
}

#[test]
fn only_the_left_button_selects() {
    let mut window = Window::fill(selectable(SAMPLE));

    window.move_to(30.0, 5.0);
    window.button(PointerKind::Down, 30.0, 5.0, PointerButton::Right, 1);
    window.move_to(60.0, 5.0);
    window.button(PointerKind::Up, 60.0, 5.0, PointerButton::Right, 1);

    assert_eq!(copied(&window), None);
    assert!(!window.events.consumed());
}

#[test]
fn a_text_that_is_not_selectable_is_not_there_for_events() {
    for text in [Text::new(SAMPLE), Text::new(SAMPLE).selectable(false)] {
        let mut window = Window::fill(text);

        assert!(window.targets_at(5.0, 5.0).is_empty());

        drag(&mut window, (1.0, 5.0), (30.0, 5.0));

        assert_eq!(copied(&window), None);
        assert!(highlights(&window).is_empty());
        assert_eq!(window.events.pointer_style(), PointerStyle::Arrow);
    }
}

#[test]
fn a_text_that_stops_being_selectable_loses_its_selection() {
    let selectable_now = State::new(true);
    let mut window = Window::fill(Text::new(SAMPLE).selectable(selectable_now.clone()));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));
    assert!(copied(&window).is_some());

    selectable_now.set(false);
    window.frame();

    assert_eq!(copied(&window), None);
    assert_eq!(window.focus.selection().selected(), None);
    assert!(highlights(&window).is_empty());

    // It is not selecting again with what it had.
    selectable_now.set(true);
    window.frame();

    assert_eq!(copied(&window), None);
    assert!(highlights(&window).is_empty());
}

#[test]
fn a_text_that_is_disabled_loses_its_selection_and_does_not_select() {
    let disabled = State::new(false);
    let mut window = Window::fill(selectable(SAMPLE).disabled(disabled.clone()));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));
    assert!(copied(&window).is_some());

    disabled.set(true);
    window.frame();

    assert_eq!(copied(&window), None);

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    assert_eq!(copied(&window), None);
}

#[test]
fn a_text_whose_content_changes_loses_its_selection() {
    let content = State::new(SAMPLE.to_owned());
    let mut window = Window::fill(Text::new(content.clone()).selectable(true));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));
    assert!(copied(&window).is_some());

    // The same content is not a change.
    content.set(SAMPLE.to_owned());
    window.frame();
    assert!(copied(&window).is_some());

    content.set("Another".to_owned());
    window.frame();

    assert_eq!(copied(&window), None);
    assert_eq!(window.focus.selection().selected(), None);
    assert!(highlights(&window).is_empty());
}

#[test]
fn the_pointer_is_the_text_pointer_over_the_text_and_while_a_press_on_it_lasts() {
    let mut window = Window::fill(selectable(SAMPLE));

    window.move_to(30.0, 5.0);
    assert_eq!(window.events.pointer_style(), PointerStyle::Text);

    window.move_to(30.0, 60.0);
    assert_eq!(window.events.pointer_style(), PointerStyle::Arrow);

    window.move_to(30.0, 5.0);
    window.down(30.0, 5.0);
    window.move_to(30.0, 60.0);
    assert_eq!(window.events.pointer_style(), PointerStyle::Text);

    window.up(30.0, 60.0);
    assert_eq!(window.events.pointer_style(), PointerStyle::Arrow);
}

#[test]
fn a_pointer_style_given_to_the_text_is_the_one_over_it() {
    let mut window = Window::fill(selectable(SAMPLE).pointer_style(PointerStyle::Pointer));

    window.move_to(30.0, 5.0);

    assert_eq!(window.events.pointer_style(), PointerStyle::Pointer);

    // It still selects.
    drag(&mut window, (1.0, 5.0), (30.0, 5.0));
    assert_eq!(copied(&window).as_deref(), Some("Hell"));

    // A style given to a view around the text is not given to the text.
    let mut window = Window::fill(
        selectable(SAMPLE)
            .frame(100.0, 30.0)
            .pointer_style(PointerStyle::Pointer),
    );

    window.move_to(30.0, 5.0);

    assert_eq!(window.events.pointer_style(), PointerStyle::Text);
}

#[test]
fn a_text_inside_a_view_with_a_click_does_not_select() {
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let mut window =
        Window::fill(selectable(SAMPLE).on_click(move |_| counted.set(counted.get() + 1)));

    window.click(30.0, 5.0);

    assert_eq!(clicks.get(), 1);
    assert_eq!(copied(&window), None);
    assert!(highlights(&window).is_empty());
    assert_ne!(window.events.pointer_style(), PointerStyle::Text);
}

#[test]
fn a_text_inside_a_view_with_an_activation_or_a_double_click_does_not_select() {
    let mut window = Window::fill(selectable(SAMPLE).on_activate(|| {}));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));
    assert_eq!(copied(&window), None);

    let mut window = Window::fill(selectable(SAMPLE).on_double_click(|_| {}));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));
    assert_eq!(copied(&window), None);
}

#[test]
fn selecting_does_not_give_the_text_focus() {
    let mut window = Window::fill(selectable(SAMPLE));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    assert!(copied(&window).is_some());
    assert_eq!(window.focus.focused(), None);
}

#[test]
fn the_press_is_taken_for_good_so_that_a_gesture_around_the_text_does_not_get_it() {
    let drags = Rc::new(Cell::new(0));
    let counted = drags.clone();
    let mut window = Window::fill(
        selectable(SAMPLE)
            .recognize(DragGesture::new().on_changed(move |_| counted.set(counted.get() + 1))),
    );

    drag(&mut window, (1.0, 5.0), (60.0, 5.0));

    assert_eq!(drags.get(), 0);
    assert!(copied(&window).is_some());
}

#[test]
fn positions_are_found_on_every_line_of_a_wrapped_text_for_every_alignment() {
    for alignment in [
        TextAlignment::Leading,
        TextAlignment::Center,
        TextAlignment::Trailing,
    ] {
        let text = selectable("ab\nabcdefgh").multiline_text_alignment(alignment);
        let mut window = Window::fill(text);

        // From the start of the second line to beyond its end: all of that line, and no more.
        drag(&mut window, (1.0, 25.0), (300.0, 25.0));

        assert_eq!(
            copied(&window).as_deref(),
            Some("abcdefgh"),
            "{alignment:?}"
        );

        let shown = highlights(&window);

        assert_eq!(shown.len(), 1, "{alignment:?}");
        assert!(
            (shown[0].0.y - 20.43).abs() < 0.01,
            "{alignment:?}: {shown:?}"
        );
    }
}

#[test]
fn a_selection_over_several_lines_is_shown_line_by_line() {
    let mut window = Window::fill(selectable("one\ntwo\nthree"));

    drag(&mut window, (1.0, 5.0), (300.0, 300.0));

    let shown = highlights(&window);

    assert_eq!(shown.len(), 3, "{shown:?}");
    assert_eq!(copied(&window).as_deref(), Some("one\ntwo\nthree"));
}

#[test]
fn text_a_line_limit_leaves_out_is_not_part_of_a_selection() {
    let mut window = Window::fill(selectable("one\ntwo\nthree").line_limit(1));

    drag(&mut window, (1.0, 5.0), (300.0, 300.0));

    let text = copied(&window).expect("something is selected");

    assert!(!text.contains("two") && !text.contains("three"), "{text:?}");
}

#[test]
fn a_window_has_one_selected_text_and_a_press_in_another_one_takes_it() {
    let mut window = Window::fill(
        VStack::new()
            .alignment(HorizontalAlignment::Leading)
            .spacing(0.0)
            .child(selectable("first line"))
            .child(selectable("second line")),
    );

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));
    assert!(copied(&window).unwrap().starts_with("fir"));
    assert_eq!(highlights(&window).len(), 1);

    drag(&mut window, (1.0, 25.0), (30.0, 25.0));

    // Only the second one is selected, and shown so.
    assert!(copied(&window).unwrap().starts_with("sec"));

    let shown = highlights(&window);

    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].0.y > 15.0, "{shown:?}");
}

fn primary() -> Modifiers {
    elg_platform::primary_modifier()
}

/// Sends the key going down with the modifiers, and whether anything took it.
fn key_down(window: &mut Window, key: Key, modifiers: Modifiers) -> bool {
    let mut event = KeyEvent::new(KeyKind::Down, key);

    event.modifiers = modifiers;
    window.events.key(event);

    window.events.consumed()
}

#[test]
fn a_press_outside_the_selected_text_clears_it_whatever_the_button() {
    for button in [
        PointerButton::Left,
        PointerButton::Right,
        PointerButton::Middle,
    ] {
        let mut window = Window::fill(selectable(SAMPLE));

        drag(&mut window, (1.0, 5.0), (30.0, 5.0));
        assert!(copied(&window).is_some());

        // A release elsewhere is not a press.
        window.move_to(80.0, 80.0);
        window.button(PointerKind::Up, 80.0, 80.0, button, 1);
        assert!(copied(&window).is_some(), "{button:?}");

        window.button(PointerKind::Down, 80.0, 80.0, button, 1);

        assert_eq!(copied(&window), None, "{button:?}");
        assert_eq!(window.focus.selection().selected(), None, "{button:?}");
        assert!(highlights(&window).is_empty(), "{button:?}");
    }
}

#[test]
fn a_press_that_is_not_the_left_button_on_the_selected_text_keeps_it() {
    let mut window = Window::fill(selectable(SAMPLE));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    window.move_to(10.0, 5.0);
    window.button(PointerKind::Down, 10.0, 5.0, PointerButton::Right, 1);

    assert_eq!(copied(&window).as_deref(), Some("Hell"));
}

#[test]
fn a_press_on_a_view_with_a_click_clears_the_selection_before_it_is_dispatched() {
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let mut window = Window::fill(
        VStack::new()
            .alignment(HorizontalAlignment::Leading)
            .spacing(0.0)
            .child(selectable(SAMPLE))
            .child(
                square()
                    .frame(40.0, 40.0)
                    .on_click(move |_| counted.set(counted.get() + 1)),
            ),
    );

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));
    window.click(10.0, 40.0);

    assert_eq!(clicks.get(), 1);
    assert_eq!(copied(&window), None);
}

#[test]
fn the_primary_modifier_with_c_copies_the_selected_text_and_takes_the_key() {
    let mut window = Window::fill(selectable(SAMPLE));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    assert!(key_down(&mut window, Key::Letter('C'), primary()));
    assert_eq!(window.events.take_copied().as_deref(), Some("Hell"));
    assert_eq!(window.events.take_copied(), None);

    // The selection stays.
    assert_eq!(copied(&window).as_deref(), Some("Hell"));
}

#[test]
fn a_line_break_is_in_what_is_copied_only_where_the_content_has_one() {
    // In 50 points the words are one to a line, and the content has no line break.
    let mut window = Window::top_leading(selectable("aaa bbb ccc"));

    window.click(25.0, 5.0);
    assert!(key_down(&mut window, Key::Letter('A'), primary()));
    assert!(highlights(&window).len() > 1);

    assert!(key_down(&mut window, Key::Letter('C'), primary()));
    assert_eq!(window.events.take_copied().as_deref(), Some("aaa bbb ccc"));
}

#[test]
fn other_keys_and_modifiers_do_not_copy() {
    let mut window = Window::fill(selectable(SAMPLE));
    let primary = primary();

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    let others = [
        (Key::Letter('C'), Modifiers::default()),
        (
            Key::Letter('C'),
            Modifiers {
                shift: true,
                ..primary
            },
        ),
        (
            Key::Letter('C'),
            Modifiers {
                alt: true,
                ..primary
            },
        ),
        (Key::Letter('X'), primary),
        (Key::Letter('V'), primary),
    ];

    for (key, modifiers) in others {
        assert!(
            !key_down(&mut window, key, modifiers),
            "{key:?} {modifiers:?}"
        );
        assert_eq!(window.events.take_copied(), None);
    }

    // A release is not a press.
    let mut up = KeyEvent::new(KeyKind::Up, Key::Letter('C'));

    up.modifiers = primary;
    window.events.key(up);

    assert!(!window.events.consumed());
    assert_eq!(window.events.take_copied(), None);
}

#[test]
fn nothing_is_copied_and_the_key_goes_on_without_a_selection_that_is_not_empty() {
    let mut window = Window::fill(selectable(SAMPLE));

    assert!(!key_down(&mut window, Key::Letter('C'), primary()));

    // A press with no drag has an empty selection.
    window.click(30.0, 5.0);

    assert!(!key_down(&mut window, Key::Letter('C'), primary()));
    assert_eq!(window.events.take_copied(), None);
}

#[test]
fn a_handler_on_the_route_that_takes_the_key_is_asked_first() {
    let seen = Rc::new(Cell::new(0));
    let counted = seen.clone();
    let mut window = Window::fill(selectable(SAMPLE).on_key(move |_| {
        counted.set(counted.get() + 1);

        true
    }));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    assert!(key_down(&mut window, Key::Letter('C'), primary()));
    assert_eq!(seen.get(), 1);
    assert_eq!(window.events.take_copied(), None);
}

#[test]
fn the_primary_modifier_with_a_selects_all_of_the_selected_text_even_after_a_plain_click() {
    let mut window = Window::fill(selectable("one two"));

    window.click(30.0, 5.0);
    assert_eq!(copied(&window), None);

    assert!(key_down(&mut window, Key::Letter('A'), primary()));
    assert_eq!(copied(&window).as_deref(), Some("one two"));
    assert_eq!(highlights(&window).len(), 1);

    // Without the modifier, or a selected text, the key goes on.
    assert!(!key_down(
        &mut window,
        Key::Letter('A'),
        Modifiers::default()
    ));

    let mut other = Window::fill(selectable("one two"));

    assert!(!key_down(&mut other, Key::Letter('A'), primary()));
}

#[test]
fn select_all_leaves_out_what_a_line_limit_leaves_out() {
    let mut window = Window::fill(selectable("one\ntwo\nthree").line_limit(1));

    window.click(5.0, 5.0);

    assert!(key_down(&mut window, Key::Letter('A'), primary()));

    let text = copied(&window).expect("all of what is shown is selected");

    assert!(text.starts_with("one") && !text.contains("two"), "{text:?}");
}

#[test]
fn a_selected_text_that_is_removed_is_not_copied() {
    let mut window = Window::fill(selectable(SAMPLE));

    drag(&mut window, (1.0, 5.0), (30.0, 5.0));

    let id = *window.path_at(5.0, 5.0).last().expect("the text");

    window.tree.remove(id);
    window.changed();

    assert!(!key_down(&mut window, Key::Letter('C'), primary()));
    assert_eq!(window.events.take_copied(), None);
    assert_eq!(window.focus.selection().selected(), None);
}
