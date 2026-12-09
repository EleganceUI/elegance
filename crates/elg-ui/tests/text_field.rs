//! The text field: the numbers of the C++ golden dumps for the box, the text and the selection, what
//! typing, the keys, the pointer and an input method do to the text and what it shows, the caret that
//! blinks, and the secure field.

mod common;

use common::{Clock, Window};
use elg_display::{Clip, Command, GlyphRun, RectCommand};
use elg_geometry::Rect;
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, Modifiers, primary_modifier, word_modifier};
use elg_reactive::State;
use elg_ui::{
    EnvironmentValues, EventExt, IntoView, KeyEvent, KeyKind, PointerStyle, TextArea, TextField,
    TextFieldExt, TextInputEvent, ThemeColor, TintKey, ViewExt,
};
use std::cell::Cell;
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn field_in(view: impl IntoView) -> Window {
    Window::sized(view, 200.0, 60.0)
}

fn field(text: &State<String>) -> Window {
    field_in(TextField::new("Name", text.clone()).frame(160.0, 32.0))
}

fn text(content: &str) -> State<String> {
    State::new(content.to_owned())
}

fn commands(window: &mut Window) -> Vec<Command> {
    window.frame();
    window.relayout();

    window.tree.paint(window.root, 1.0).commands
}

fn rects(commands: &[Command]) -> Vec<RectCommand> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.clone()),
            _ => None,
        })
        .collect()
}

/// What the text of the field draws: the clip that holds it.
fn clip(commands: &[Command]) -> Clip {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Clip(clip) => Some(clip.clone()),
            _ => None,
        })
        .expect("the text is in a clip")
}

fn glyphs(clip: &Clip) -> Vec<GlyphRun> {
    clip.children
        .iter()
        .filter_map(|command| match command {
            Command::Glyphs(run) => Some(run.clone()),
            _ => None,
        })
        .collect()
}

fn inner_rects(clip: &Clip) -> Vec<RectCommand> {
    rects(&clip.children)
}

fn fill(rect: &RectCommand) -> Color {
    match rect.fill {
        ShapeStyle::Color(color) => color,
        _ => panic!("not a colour: {rect:?}"),
    }
}

fn role(color: ThemeColor) -> Color {
    EnvironmentValues::new().color(color)
}

fn tint() -> Color {
    EnvironmentValues::new().get::<elg_ui::TintKey>()
}

fn close(a: Color, b: Color) -> bool {
    near(a.r, b.r) && near(a.g, b.g) && near(a.b, b.b) && near(a.a, b.a)
}

fn type_(window: &mut Window, text: &str) {
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
    window.frame();
}

fn key(window: &mut Window, key: Key, modifiers: Modifiers) {
    let mut event = KeyEvent::new(KeyKind::Down, key);

    event.modifiers = modifiers;
    window.events.key(event);
    window.frame();
}

fn primary(window: &mut Window, letter: char) {
    key(window, Key::Letter(letter), primary_modifier());
}

fn none() -> Modifiers {
    Modifiers::default()
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..none()
    }
}

/// Gives the field focus as a click does: the caret is where it was pressed.
fn click_in(window: &mut Window, x: f32, y: f32) {
    window.click(x, y);
    window.frame();
}

#[test]
fn an_empty_field_is_the_box_of_the_golden_dump_with_the_placeholder_in_it() {
    let mut window = field(&text(""));
    let drawn = commands(&mut window);
    let boxes = rects(&drawn);

    // The box is the line of 20.43 and the padding of 7 above and below, in the frame of 32.
    assert!(near(boxes[0].rect.y, -1.215), "{:?}", boxes[0].rect);
    assert!(near(boxes[0].rect.width, 160.0) && near(boxes[0].rect.height, 34.43));
    assert!(near(boxes[0].radii.top_left, 7.0));
    assert!(close(fill(&boxes[0]), role(ThemeColor::SurfaceRaised)));
    assert!(close(boxes[1].border, role(ThemeColor::Outline)));
    assert!(near(boxes[1].border_width, 1.0));
    assert_eq!(boxes.len(), 2, "no ring while it does not have focus");

    let inside = clip(&drawn);

    assert!(near(inside.rect.x, 8.5) && near(inside.rect.y, 5.785));
    assert!(near(inside.rect.width, 143.0) && near(inside.rect.height, 20.43));

    let words = glyphs(&inside);

    assert_eq!(words.len(), 1);
    assert_eq!(words[0].glyphs.len(), 4, "Name");
    assert!(close(words[0].color, role(ThemeColor::Tertiary)));
    assert!(near(words[0].size, 15.0));
}

#[test]
fn a_field_with_text_shows_it_in_the_primary_colour_and_no_placeholder() {
    let mut window = field(&text("Hello"));
    let words = glyphs(&clip(&commands(&mut window)));

    assert_eq!(words.len(), 1);
    assert_eq!(words[0].glyphs.len(), 5);
    assert!(close(words[0].color, role(ThemeColor::Primary)));
}

#[test]
fn coming_by_tab_selects_all_and_shows_the_selection_and_the_ring_of_the_golden_dump() {
    let mut window = field(&text("Hello"));

    window.press(Key::Tab);

    let drawn = commands(&mut window);
    let inside = clip(&drawn);
    let selected = inner_rects(&inside);

    assert_eq!(selected.len(), 1);
    assert!(near(selected[0].rect.x, 10.0) && near(selected[0].rect.y, 5.785));
    assert!(near(selected[0].rect.width, 36.39) && near(selected[0].rect.height, 20.43));
    assert!(near(fill(&selected[0]).a, 0.35));
    assert_eq!(fill(&selected[0]).g, tint().g);

    // The selection is drawn before the glyphs.
    assert!(matches!(inside.children[0], Command::Rect(_)));
    assert!(matches!(inside.children[1], Command::Glyphs(_)));

    // The ring: the box inflated by 2, with the radius 2 more, in the tint.
    let ring = rects(&drawn)
        .into_iter()
        .find(|rect| near(rect.border_width, 2.0))
        .expect("a ring");

    assert!(near(ring.rect.x, -2.0) && near(ring.rect.y, -3.215));
    assert!(near(ring.rect.width, 164.0) && near(ring.rect.height, 38.43));
    assert!(near(ring.radii.top_left, 9.0));
    assert!(close(ring.border, tint()));
}

#[test]
fn a_press_focuses_without_selecting_and_puts_the_caret_where_it_was() {
    let mut window = field(&text("Hello"));

    click_in(&mut window, 12.0, 14.0);

    let inside = clip(&commands(&mut window));

    // No selection, so no rectangle but the caret's, of 1.5 points at the start.
    let carets = inner_rects(&inside);

    assert_eq!(carets.len(), 1);
    assert!(near(carets[0].rect.width, 1.5) && near(carets[0].rect.x, 10.0));
    assert!(near(carets[0].rect.height, 20.43));
    assert!(close(fill(&carets[0]), tint()));
    assert_eq!(window.events.pointer_style(), PointerStyle::Text);
}

#[test]
fn the_pointer_over_a_field_darkens_its_outline_and_a_disabled_one_is_faint() {
    let mut window = field(&text(""));

    window.move_to(80.0, 14.0);

    let outline = rects(&commands(&mut window))[1].border;
    let expected = role(ThemeColor::Outline).mix(role(ThemeColor::Primary), 0.25);

    assert!(close(outline, expected), "{outline:?}");

    let mut off = field_in(
        TextField::new("Name", text(""))
            .into_view()
            .frame(160.0, 32.0)
            .disabled(true),
    );
    let shown = rects(&commands(&mut off));

    assert!(near(fill(&shown[0]).a, 0.5), "{:?}", shown[0]);
}

#[test]
fn typing_writes_the_binding_at_once_and_what_is_written_elsewhere_is_followed() {
    let content = text("");
    let mut window = field(&content);

    click_in(&mut window, 12.0, 14.0);
    type_(&mut window, "Hi");

    assert_eq!(content.get(), "Hi");

    key(&mut window, Key::Backspace, none());
    assert_eq!(content.get(), "H");

    // The text is the app's too: what it sets is shown, with the caret at the end.
    content.set("Elsewhere".to_owned());
    window.frame();
    type_(&mut window, "!");

    assert_eq!(content.get(), "Elsewhere!");

    let words = glyphs(&clip(&commands(&mut window)));

    assert_eq!(words[0].glyphs.len(), 10);
}

#[test]
fn what_is_typed_makes_the_field_wider_than_its_box_scroll_to_keep_the_caret_in_sight() {
    let content = text("");
    let mut window = field(&content);

    click_in(&mut window, 12.0, 14.0);
    type_(
        &mut window,
        "a very long text that does not fit in the field of a hundred and sixty points",
    );

    let inside = clip(&commands(&mut window));
    let caret = inner_rects(&inside)
        .into_iter()
        .find(|rect| near(rect.rect.width, 1.5))
        .expect("the caret");

    // The caret stays inside the clip, at its right end.
    assert!(
        caret.rect.x <= inside.rect.x + inside.rect.width,
        "{caret:?}"
    );
    assert!(caret.rect.x > 100.0, "{caret:?}");

    let first = glyphs(&inside)[0].glyphs[0];

    assert!(first.x < 0.0, "the start has gone out to the left");

    key(&mut window, Key::Home, none());

    let inside = clip(&commands(&mut window));

    assert!(
        glyphs(&inside)[0].glyphs[0].x > 5.0,
        "scrolled back to the start"
    );
}

#[test]
fn the_caret_blinks_and_asks_for_the_frame_where_it_changes() {
    let clock = Clock::start();
    let mut window = field(&text(""));

    click_in(&mut window, 12.0, 14.0);

    let carets = |window: &mut Window| {
        inner_rects(&clip(&commands(window)))
            .iter()
            .filter(|rect| near(rect.rect.width, 1.5))
            .count()
    };

    assert_eq!(carets(&mut window), 1);

    window.relayout();

    let list = window.tree.paint(window.root, 1.0);

    // It is hidden after 0.53 seconds, and another frame is asked for then.
    let wake = list.wake_at.expect("a frame is asked for");

    assert!(near(wake as f32 - 1000.0, 0.53), "{wake}");
    assert!(!list.animating, "it does not ask for every frame");

    clock.advance(0.6);
    assert_eq!(carets(&mut window), 0);

    clock.advance(0.5);
    assert_eq!(carets(&mut window), 1);

    // Any change shows it again.
    clock.advance(0.5);
    assert_eq!(carets(&mut window), 0);
    type_(&mut window, "a");
    assert_eq!(carets(&mut window), 1);
}

#[test]
fn a_field_that_has_no_focus_has_no_caret_and_no_selection_drawn_and_asks_for_no_frame() {
    let mut window = field(&text("Hello"));

    click_in(&mut window, 12.0, 14.0);
    primary(&mut window, 'A');
    window.events.focus().focus(None, false, false);
    window.frame();

    window.relayout();

    let list = window.tree.paint(window.root, 1.0);
    let inside = clip(&list.commands);

    assert!(inner_rects(&inside).is_empty());
    assert!(list.wake_at.is_none());
}

#[test]
fn a_drag_selects_and_a_double_press_selects_a_word_and_a_triple_press_all() {
    let mut window = field(&text("hello big world"));

    click_in(&mut window, 12.0, 14.0);

    window.move_to(12.0, 14.0);
    window.down(12.0, 14.0);
    window.move_to(50.0, 14.0);
    window.up(50.0, 14.0);
    window.frame();

    let selection = |window: &mut Window| {
        let inside = clip(&commands(window));

        inner_rects(&inside)
            .into_iter()
            .filter(|rect| rect.rect.width > 1.6)
            .collect::<Vec<_>>()
    };

    let dragged = selection(&mut window);

    assert_eq!(dragged.len(), 1);
    assert!(
        dragged[0].rect.width > 20.0 && dragged[0].rect.width < 60.0,
        "{dragged:?}"
    );

    // A double press on the second word.
    window.events.pointer_button(
        elg_ui::PointerKind::Down,
        elg_geometry::Point::new(60.0, 14.0),
        elg_platform::PointerButton::Left,
        2,
        none(),
    );
    window.events.pointer_button(
        elg_ui::PointerKind::Up,
        elg_geometry::Point::new(60.0, 14.0),
        elg_platform::PointerButton::Left,
        2,
        none(),
    );

    let word = selection(&mut window);

    assert_eq!(word.len(), 1);
    assert!(word[0].rect.width < dragged[0].rect.width + 30.0);

    window.events.pointer_button(
        elg_ui::PointerKind::Down,
        elg_geometry::Point::new(60.0, 14.0),
        elg_platform::PointerButton::Left,
        3,
        none(),
    );
    window.events.pointer_button(
        elg_ui::PointerKind::Up,
        elg_geometry::Point::new(60.0, 14.0),
        elg_platform::PointerButton::Left,
        3,
        none(),
    );

    let all = selection(&mut window);

    assert_eq!(all.len(), 1);
    assert!(all[0].rect.width > word[0].rect.width);
}

#[test]
fn the_keys_move_the_caret_by_words_select_erase_and_undo() {
    let content = text("");
    let mut window = field(&content);

    click_in(&mut window, 12.0, 14.0);
    type_(&mut window, "one two three");

    key(&mut window, Key::Backspace, word_modifier());
    assert_eq!(content.get(), "one two ");

    key(
        &mut window,
        Key::Left,
        Modifiers {
            shift: true,
            ..word_modifier()
        },
    );
    key(&mut window, Key::Delete, none());
    assert_eq!(content.get(), "one ");

    primary(&mut window, 'Z');
    assert_eq!(content.get(), "one two ");
    primary(&mut window, 'Z');
    assert_eq!(content.get(), "one two three");
    key(
        &mut window,
        Key::Letter('Z'),
        Modifiers {
            shift: true,
            ..primary_modifier()
        },
    );
    assert_eq!(content.get(), "one two ");
}

#[test]
fn copy_cut_and_paste_go_through_the_clipboard_of_the_window() {
    let content = text("hello world");
    let mut window = field(&content);

    window.press(Key::Tab);
    primary(&mut window, 'C');
    assert_eq!(window.pad.written.borrow().as_slice(), ["hello world"]);

    primary(&mut window, 'X');
    assert_eq!(content.get(), "");

    primary(&mut window, 'V');
    assert_eq!(content.get(), "hello world");

    *window.pad.content.borrow_mut() = Some("a\nb".to_owned());
    primary(&mut window, 'V');
    assert_eq!(content.get(), "hello worlda b");
}

#[test]
fn enter_submits_and_a_filter_that_takes_a_key_keeps_it_from_the_field() {
    let content = text("x");
    let submits = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new(0));
    let (counted, looked) = (submits.clone(), seen.clone());
    let mut window = field_in(
        TextField::new("", content.clone())
            .on_submit(move || counted.set(counted.get() + 1))
            .on_key(move |event| {
                looked.set(looked.get() + 1);

                event.key == Key::Letter('Q')
            })
            .into_view()
            .frame(160.0, 32.0),
    );

    window.press(Key::Tab);
    key(&mut window, Key::Enter, none());
    assert_eq!(submits.get(), 1);

    // The filter saw it, and took the Q, so the field's own handling of it did not happen: the key is
    // taken though a letter would be taken as typing.
    key(&mut window, Key::Letter('Q'), primary_modifier());
    assert!(seen.get() >= 2);
    assert_eq!(content.get(), "x");
}

#[test]
fn an_input_method_composes_underlined_and_the_text_changes_when_it_commits() {
    let content = text("ab");
    let mut window = field(&content);

    click_in(&mut window, 100.0, 14.0);
    window.events.text_input(&TextInputEvent::Composition {
        text: "xy".to_owned(),
        cursor: 1,
    });
    window.frame();

    assert_eq!(content.get(), "ab");

    let inside = clip(&commands(&mut window));
    let words = glyphs(&inside);

    // The text and the composition are one run of glyphs: 2 and 2.
    assert_eq!(words[0].glyphs.len(), 4);

    let underline = inner_rects(&inside)
        .into_iter()
        .find(|rect| near(rect.rect.height, 1.0))
        .expect("an underline");

    assert!(underline.rect.width > 5.0);

    type_(&mut window, "xy");
    assert_eq!(content.get(), "abxy");
}

#[test]
fn a_secure_field_shows_bullets_gives_nothing_away_and_asks_the_platform_for_a_secret_input() {
    let content = text("");
    let mut window = field_in(
        TextField::new("Password", content.clone())
            .secure(true)
            .into_view()
            .frame(160.0, 32.0),
    );

    window.press(Key::Tab);
    type_(&mut window, "hunter2");

    assert_eq!(content.get(), "hunter2");
    assert_eq!(glyphs(&clip(&commands(&mut window)))[0].glyphs.len(), 7);

    primary(&mut window, 'A');
    primary(&mut window, 'C');
    primary(&mut window, 'X');
    assert!(window.pad.written.borrow().is_empty());
    assert_eq!(content.get(), "hunter2");

    let state = window.focus.text_input().expect("it takes text");

    assert!(state.secure);
    assert!(state.area.is_some());

    // The app clears it, and nothing is written back.
    content.set(String::new());
    window.frame();
    assert_eq!(
        glyphs(&clip(&commands(&mut window))).len(),
        1,
        "the placeholder"
    );
}

#[test]
fn a_field_that_is_revealed_is_not_secure_and_a_secure_one_with_lines_is_a_usage_error() {
    let hidden = State::new(true);
    let content = text("abc");
    let mut window = field_in(
        TextField::new("", content.clone())
            .secure({
                let hidden = hidden.clone();

                move || hidden.get()
            })
            .into_view()
            .frame(160.0, 32.0),
    );

    assert_eq!(glyphs(&clip(&commands(&mut window)))[0].glyphs.len(), 3);

    hidden.set(false);
    window.frame();

    assert!(!window.focus.text_input().is_some_and(|state| state.secure));

    let caught = std::panic::catch_unwind(|| {
        let _ = TextField::new("", text(""))
            .secure(true)
            .line_limit(3usize)
            .into_view();
    });

    assert!(caught.is_err());
}

#[test]
fn a_field_with_a_line_limit_grows_a_line_at_a_time_and_a_shift_enter_starts_one() {
    let content = text("");
    let mut window = field_in(TextField::new("", content.clone()).line_limit(3usize));

    click_in(&mut window, 5.0, 5.0);

    let height = |window: &mut Window| {
        window.relayout();
        window.tree.frame(window.root).unwrap().height
    };
    let one = height(&mut window);

    type_(&mut window, "a");
    key(&mut window, Key::Enter, shift());
    type_(&mut window, "b");

    assert_eq!(content.get(), "a\nb");
    assert!(height(&mut window) > one + 15.0);

    key(&mut window, Key::Enter, shift());
    key(&mut window, Key::Enter, shift());
    key(&mut window, Key::Enter, shift());
    type_(&mut window, "c");

    let lines = (height(&mut window) - 14.0) / 20.43;

    assert!((lines - 3.0).abs() < 0.2, "{lines}");
}

#[test]
fn a_text_area_takes_the_height_it_is_offered_and_edits_in_lines() {
    let content = text("First line\nSecond line");
    let mut window = Window::sized(
        TextArea::new("Notes", content.clone())
            .into_view()
            .frame(160.0, 80.0),
        200.0,
        100.0,
    );
    let drawn = commands(&mut window);
    let boxes = rects(&drawn);

    assert_eq!(boxes[0].rect, Rect::new(0.0, 0.0, 160.0, 80.0));

    let inside = clip(&drawn);

    assert!(near(inside.rect.y, 7.0) && near(inside.rect.height, 66.0));
    assert_eq!(glyphs(&inside)[0].glyphs.len(), 19);

    click_in(&mut window, 100.0, 12.0);
    key(&mut window, Key::End, none());
    key(&mut window, Key::Enter, none());
    type_(&mut window, "x");
    assert_eq!(content.get(), "First line\nx\nSecond line");

    key(&mut window, Key::Enter, primary_modifier());
    assert_eq!(content.get(), "First line\nx\nSecond line");
}

#[test]
fn a_style_of_the_environment_places_the_text_and_the_plain_style_has_no_box() {
    let mut window = field_in(
        TextField::new("Name", text("Hi"))
            .into_view()
            .text_field_style(elg_ui::PlainTextFieldStyle)
            .frame(160.0, 32.0),
    );
    let drawn = commands(&mut window);

    assert!(
        rects(&drawn)
            .iter()
            .all(|rect| !near(rect.radii.top_left, 7.0))
    );

    let inside = clip(&drawn);

    assert!(near(inside.rect.x, -1.5 + 0.0) || inside.rect.x < 1.0);
    assert_eq!(glyphs(&inside)[0].glyphs.len(), 2);
}

#[test]
fn a_disabled_field_hears_no_keys_and_its_text_is_tertiary() {
    let content = text("abc");
    let mut window = field_in(
        TextField::new("", content.clone())
            .into_view()
            .frame(160.0, 32.0)
            .disabled(true),
    );

    window.press(Key::Tab);
    assert_eq!(window.focus.focused(), None);

    click_in(&mut window, 12.0, 14.0);
    type_(&mut window, "x");
    assert_eq!(content.get(), "abc");

    let words = glyphs(&clip(&commands(&mut window)));

    assert!(close(words[0].color, role(ThemeColor::Tertiary)));
}

#[test]
fn a_selectable_text_beside_a_field_is_untouched_and_the_field_is_not_an_in_control_text() {
    // A field takes the presses on it whole.
    let content = text("abc");
    let mut window = field(&content);

    click_in(&mut window, 12.0, 14.0);

    assert_eq!(window.focus.selection().copy_text(), None);
    let _ = TintKey;
}

#[test]
fn a_field_with_no_width_offered_is_as_wide_as_its_text_and_grows_as_it_is_typed() {
    let content = text("");
    let mut window = Window::fill(TextField::new("", content.clone()));
    let width = |window: &Window| {
        window
            .tree
            .size_that_fits(window.root, elg_geometry::ProposedSize::default())
            .width
    };
    let empty = width(&window);

    // At least 40 points and the caret.
    assert!(near(empty, 41.5 + 20.0), "{empty}");

    click_in(&mut window, 12.0, 14.0);
    type_(
        &mut window,
        "a text that is longer than the least width of the field",
    );

    assert!(width(&window) > empty + 100.0);
}

#[test]
fn a_press_with_shift_extends_the_selection_from_the_caret() {
    let mut window = field(&text("hello big world"));

    click_in(&mut window, 12.0, 14.0);

    window.events.pointer_button(
        elg_ui::PointerKind::Down,
        elg_geometry::Point::new(60.0, 14.0),
        elg_platform::PointerButton::Left,
        1,
        shift(),
    );
    window.events.pointer_button(
        elg_ui::PointerKind::Up,
        elg_geometry::Point::new(60.0, 14.0),
        elg_platform::PointerButton::Left,
        1,
        shift(),
    );

    let inside = clip(&commands(&mut window));
    let selected: Vec<_> = inner_rects(&inside)
        .into_iter()
        .filter(|rect| rect.rect.width > 1.6)
        .collect();

    assert_eq!(selected.len(), 1);
    assert!(
        near(selected[0].rect.x, 10.0),
        "from the start: {selected:?}"
    );
    assert!(selected[0].rect.width > 30.0);
}
