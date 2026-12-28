//! Where the characters of an input are, as the app is told.

mod common;

use common::{Window, square};
use elg_geometry::{HorizontalAlignment, Point, Rect};
use elg_platform::Key;
use elg_reactive::{Binding, State, flush_effects};
use elg_render::display::{Command, GlyphRun};
use elg_ui::{
    EffectsExt, ForEach, PlainTextFieldStyle, Prop, ScrollPosition, ScrollView, TextArea,
    TextField, TextGeometry, TextSelection, VStack, ViewExt,
};
use std::cell::RefCell;
use std::rc::Rc;

fn runs(commands: &[Command], found: &mut Vec<GlyphRun>) {
    for command in commands {
        match command {
            Command::Glyphs(run) => found.push(run.clone()),
            Command::Clip(clip) => runs(&clip.children, found),
            Command::Scroll(scroll) => {
                let mut inside = Vec::new();

                runs(&scroll.children, &mut inside);

                for run in &mut inside {
                    for glyph in &mut run.glyphs {
                        glyph.x -= scroll.offset.x;
                        glyph.y -= scroll.offset.y;
                    }
                }

                found.extend(inside);
            }
            _ => {}
        }
    }
}

/// Where the glyph `index` is drawn in the window: its left, and its baseline.
fn glyph(window: &mut Window, index: usize) -> (f32, f32) {
    window.frame();
    window.relayout();

    let mut found = Vec::new();

    runs(&window.tree.paint(window.root, 1.0).commands, &mut found);

    let glyph = found.iter().flat_map(|run| &run.glyphs).nth(index).unwrap();

    (glyph.x, glyph.y)
}

fn is_at(place: Rect, (x, baseline): (f32, f32)) -> bool {
    (place.x - x).abs() < 1.5 && place.y < baseline && place.y + place.height > baseline
}

fn area(text: State<String>, geometry: TextGeometry) -> TextArea {
    TextArea::new("Write", text)
        .style(PlainTextFieldStyle)
        .geometry(geometry)
}

fn middle(of: Rect) -> Point {
    Point::new(of.x + of.width / 2.0, of.y + of.height / 2.0)
}

#[test]
fn a_character_is_told_where_it_is_drawn_on_every_line() {
    let geometry = TextGeometry::new();
    // "three" is on a line of its own, as it does not fit next to the others.
    let text = State::new("one two three\nfour".to_owned());
    let mut window = Window::sized(
        area(text, geometry).frame(60.0, 100.0).offset(30.0, 40.0),
        300.0,
        200.0,
    );
    let first = glyph(&mut window, 0);
    // A space has no glyph.
    let (three, four) = (glyph(&mut window, 6), glyph(&mut window, 11));

    assert!(first.0 >= 30.0 && three.1 > first.1 && four.1 > three.1);
    assert!(is_at(geometry.rect_at(0).unwrap(), first));
    assert!(is_at(geometry.rect_at("one two ".len()).unwrap(), three));
    assert!(is_at(
        geometry.rect_at("one two three\n".len()).unwrap(),
        four
    ));

    // As wide as the character, and nothing where the line ends.
    let (o, n) = (geometry.rect_at(0).unwrap(), geometry.rect_at(1).unwrap());

    assert!(
        o.width > 3.0 && (o.x + o.width - n.x).abs() < 0.1,
        "{o:?} {n:?}"
    );
    assert_eq!(geometry.rect_at("one two three".len()).unwrap().width, 0.0);
    assert_eq!(geometry.rect_at(usize::MAX).unwrap().width, 0.0);
}

#[test]
fn characters_are_side_by_side_where_the_direction_of_reading_changes() {
    let geometry = TextGeometry::new();
    let text = "abc \u{05D0}\u{05D1}\u{05D2} 123";
    let mut window = Window::sized(
        area(State::new(text.to_owned()), geometry).frame(200.0, 40.0),
        200.0,
        40.0,
    );

    glyph(&mut window, 0);

    let mut places: Vec<Rect> = text
        .char_indices()
        .map(|(byte, _)| geometry.rect_at(byte).unwrap())
        .collect();

    places.sort_by(|a, b| a.x.total_cmp(&b.x));

    for pair in places.windows(2) {
        assert!(
            pair[0].width > 0.0 && (pair[0].x + pair[0].width - pair[1].x).abs() < 0.1,
            "{pair:?}"
        );
    }
}

#[test]
fn a_point_has_the_place_that_is_nearest_to_it() {
    let geometry = TextGeometry::new();
    let text = State::new("one two three\nfour".to_owned());
    let mut window = Window::sized(
        area(text, geometry).frame(60.0, 100.0).offset(30.0, 40.0),
        300.0,
        200.0,
    );

    glyph(&mut window, 0);

    for (byte, _) in text
        .peek()
        .char_indices()
        .filter(|(_, c)| !c.is_whitespace())
    {
        let place = geometry.rect_at(byte).unwrap();
        let before = Point::new(place.x + place.width * 0.2, middle(place).y);
        let after = Point::new(place.x + place.width * 0.8, middle(place).y);

        assert_eq!(geometry.byte_at(before), Some(byte));
        assert_eq!(geometry.byte_at(after), Some(byte + 1));
    }

    assert_eq!(geometry.byte_at(Point::new(-50.0, -50.0)), Some(0));
    assert_eq!(
        geometry.byte_at(Point::new(900.0, 900.0)),
        Some(text.peek().len())
    );
}

#[test]
fn what_is_told_is_in_the_window_where_the_input_is_scrolled() {
    let geometry = TextGeometry::new();
    let position = ScrollPosition::new();
    let text = State::new("one\ntwo".to_owned());
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .alignment(HorizontalAlignment::Leading)
                .child(area(text, geometry).frame(200.0, 60.0))
                .child(square().frame(200.0, 600.0)),
        )
        .position(position.clone())
        .frame(200.0, 100.0),
        300.0,
        200.0,
    );
    let two = glyph(&mut window, 3);
    let before = geometry.rect_at(4).unwrap();

    assert!(is_at(before, two));

    position.scroll_to_offset(Point::new(0.0, 15.0), false);

    let two = glyph(&mut window, 3);
    let after = geometry.rect_at(4).unwrap();

    assert!(
        (before.y - after.y - 15.0).abs() < 0.1,
        "{before:?} {after:?}"
    );
    assert!(is_at(after, two));
    assert_eq!(
        geometry.byte_at(middle(after)).map(|byte| byte / 4),
        Some(1)
    );
}

#[test]
fn an_edit_is_answered_for_before_it_is_drawn() {
    let geometry = TextGeometry::new();
    let text = State::new("one".to_owned());
    let seen = Rc::new(RefCell::new(None));
    let own = seen.clone();
    let mut window = Window::sized(
        TextField::new("Name", text)
            .style(PlainTextFieldStyle)
            .geometry(geometry)
            .on_submit(move || *own.borrow_mut() = geometry.rect_at(8))
            .frame(200.0, 24.0),
        300.0,
        200.0,
    );

    glyph(&mut window, 0);
    window.click(100.0, 12.0);
    window.frame();
    window
        .events
        .text_input(&elg_ui::TextInputEvent::Commit(" three".into()));
    window.frame();
    window.press(Key::Enter);

    let told = seen.take().unwrap();
    let last = glyph(&mut window, 7);

    assert_eq!(text.peek(), "one three");
    assert!(is_at(told, last), "{told:?} {last:?}");
}

#[test]
fn it_is_of_the_input_that_has_it_and_of_none_when_that_is_gone() {
    let geometry = TextGeometry::new();
    let shown = State::new(0);
    let (one, two) = (State::new("one".to_owned()), State::new("two".to_owned()));

    assert_eq!(geometry.rect_at(0), None);
    assert_eq!(geometry.byte_at(Point::default()), None);

    let other = TextGeometry::new();
    let given = move |here: bool| if here { geometry } else { other };
    let mut window = Window::sized(
        ForEach::new(
            Prop::from_fn(move || (shown.get()..2).take(1).collect::<Vec<i32>>()),
            |_| 0,
            move |now: &i32| {
                VStack::new()
                    .child(area(one, given(*now == 0)).frame(200.0, 40.0))
                    .child(area(two, given(*now != 0)).frame(200.0, 40.0))
            },
        ),
        300.0,
        200.0,
    );

    glyph(&mut window, 0);

    let first = geometry.rect_at(0).unwrap();

    assert!(first.y < other.rect_at(0).unwrap().y);

    // The two are swapped, and neither forgets the input that it was given to.
    shown.set(1);
    glyph(&mut window, 0);
    assert_eq!(other.rect_at(0), Some(first));
    assert!(geometry.rect_at(0).unwrap().y > first.y);

    shown.set(2);
    flush_effects();
    window.frame();
    assert_eq!(geometry.rect_at(0), None);
    assert_eq!(other.byte_at(Point::default()), None);
}

#[test]
fn an_arrow_can_lead_from_one_input_to_the_character_below_in_another() {
    let (above, below) = (TextGeometry::new(), TextGeometry::new());
    let (one, two) = (
        State::new("iiiiiiii".to_owned()),
        State::new("WWWWWWWW".to_owned()),
    );
    let (at, to) = (
        State::new(TextSelection::caret(6)),
        State::new(TextSelection::caret(0)),
    );
    let mut window = Window::sized(
        VStack::new()
            .child(
                area(one, above)
                    .selection(at)
                    .on_key(move |event| {
                        let leads = event.key == Key::Down;

                        if leads {
                            let caret = above.rect_at(at.peek().caret).unwrap();
                            let line = below.rect_at(0).unwrap();
                            let byte = below.byte_at(Point::new(caret.x, middle(line).y));

                            to.set(TextSelection::caret(byte.unwrap()));
                        }

                        leads
                    })
                    .frame(200.0, 30.0),
            )
            .child(area(two, below).selection(to).frame(200.0, 30.0)),
        200.0,
        60.0,
    );

    glyph(&mut window, 0);
    window.click(195.0, 15.0);
    window.press(Key::Down);

    let caret = above.rect_at(at.peek().caret).unwrap().x;
    let landed = below.rect_at(to.peek().caret).unwrap();

    assert!(
        to.peek().caret > 0 && to.peek().caret < 6,
        "{:?}",
        to.peek()
    );
    assert!(
        (landed.x - caret).abs() <= landed.width,
        "{landed:?} {caret}"
    );
}

#[test]
fn a_view_in_the_text_is_one_character() {
    let geometry = TextGeometry::new();
    let text = State::new("to @ada now".to_owned());
    let mut window = Window::sized(
        area(text, geometry)
            .format(|text| text.replace(3..7, square().frame(50.0, 10.0)))
            .frame(200.0, 40.0),
        200.0,
        40.0,
    );

    glyph(&mut window, 0);

    let pill = geometry.rect_at(3).unwrap();

    assert!((pill.width - 50.0).abs() < 0.1, "{pill:?}");
    assert_eq!(
        geometry.byte_at(Point::new(pill.x + 45.0, middle(pill).y)),
        Some(7)
    );
}

#[test]
fn it_has_no_answer_for_what_is_told_in_the_middle_of_an_update() {
    let geometry = TextGeometry::new();
    let (selection, answers) = (State::new(TextSelection::caret(0)), State::new(Vec::new()));
    let told = Binding::new(
        move || selection.get(),
        move |new| {
            let mut all = answers.peek();

            all.push(geometry.rect_at(0));
            answers.set(all);
            selection.set(new);
        },
    );
    let mut window = Window::sized(
        area(State::new("wide".to_owned()), geometry)
            .selection(told)
            .frame(200.0, 40.0),
        200.0,
        40.0,
    );

    glyph(&mut window, 0);
    assert!(geometry.rect_at(0).is_some());

    // It is cut back to the text that there is, which the binding is told of.
    selection.set(TextSelection::ALL);
    window.frame();
    assert_eq!(selection.peek(), TextSelection::range(0, 4));
    assert_eq!(answers.peek(), [None]);
}
