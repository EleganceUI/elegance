//! The text field: the numbers of the C++ golden dumps for the box, the text and the selection, what
//! typing, the keys, the pointer and an input method do to the text and what it shows, the caret that
//! blinks, and the secure field.

// Helpers and imports for the tests that follow in the next change.
#![allow(dead_code, unused_imports)]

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
