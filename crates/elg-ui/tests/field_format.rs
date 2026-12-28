//! The format of an input: parts of its text that have a font, a colour, a highlight or lines of their own,
//! and views in the place of others, asked for when the text changes.

mod common;

use common::Window;
use elg_core::{AppCode, ErrorAction, begin_app_errors, end_app_errors, handle_app_errors};
use elg_geometry::{CornerRadii, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::State;
use elg_render::display::{Clip, Command, GlyphRun, RectCommand};
use elg_ui::{
    EventExt, IntoView, KeyEvent, KeyKind, LayoutExt, Rectangle, ShapeExt, Text, TextArea, TextExt,
    TextField, TextFormat, TextInputEvent,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const RED: Color = Color::new(1.0, 0.0, 0.0, 1.0);
const YELLOW: Color = Color::new(1.0, 1.0, 0.0, 1.0);

fn field_with(text: &State<String>, format: impl Fn(&TextFormat) + 'static) -> Window {
    Window::sized(
        TextField::new("Name", *text)
            .format(format)
            .into_view()
            .frame(180.0, 32.0),
        200.0,
        60.0,
    )
}

fn commands(window: &mut Window) -> Vec<Command> {
    window.frame();
    window.relayout();

    window.tree.paint(window.root, 1.0).commands
}

fn clip(commands: &[Command]) -> Clip {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Clip(clip) => Some(clip.clone()),
            _ => None,
        })
        .expect("the text is in a clip")
}

fn glyph_runs(clip: &Clip) -> Vec<GlyphRun> {
    clip.children
        .iter()
        .filter_map(|command| match command {
            Command::Glyphs(run) => Some(run.clone()),
            _ => None,
        })
        .collect()
}

fn backgrounds(clip: &Clip) -> Vec<RectCommand> {
    clip.children
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) if rect.radii == CornerRadii::all(3.0) => Some(rect.clone()),
            _ => None,
        })
        .collect()
}

fn type_(window: &mut Window, text: &str) {
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
    window.frame();
}

/// Marks the word "world" in red on yellow.
fn mark_world(text: &TextFormat) {
    for (at, world) in text.match_indices("world") {
        text.style(at..at + world.len(), |t| {
            t.foreground_style(RED).highlight(YELLOW)
        });
    }
}

#[test]
fn a_format_colours_a_part_of_the_text_and_puts_a_highlight_behind_it() {
    let content = State::new("hello world".to_owned());
    let mut window = field_with(&content, mark_world);
    let inside = clip(&commands(&mut window));
    let runs = glyph_runs(&inside);

    // "hello " in the colour of the text and "world" in red.
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(runs[0].glyphs.len(), 5);
    assert_eq!(runs[1].glyphs.len(), 5);
    assert_eq!(runs[1].solid_color(), Some(RED));
    assert_ne!(runs[0].solid_color(), Some(RED));

    let marked = backgrounds(&inside);

    assert_eq!(marked.len(), 1);
    assert!(marked[0].rect.x > 20.0, "{:?}", marked[0].rect);
}

#[test]
fn the_format_runs_when_the_text_changes_and_not_for_each_frame() {
    let asked = Rc::new(Cell::new(0));
    let counted = asked.clone();
    let content = State::new("hello".to_owned());
    let mut window = field_with(&content, move |_| counted.set(counted.get() + 1));

    // The field has the focus, so that typing is its.
    window.click(100.0, 16.0);

    for _ in 0..4 {
        commands(&mut window);
    }

    let before = asked.get();

    assert!(before >= 1);

    type_(&mut window, "!");
    commands(&mut window);
    commands(&mut window);

    assert_eq!(asked.get(), before + 1);
}

#[test]
fn ranges_that_are_outside_empty_or_inside_a_character_are_cut_back_to_the_text() {
    // The accent takes bytes 1 and 2.
    let content = State::new("h\u{e9}llo wor".to_owned());
    let mut window = field_with(&content, |text| {
        let (backwards_from, backwards_to) = (4, 3);

        text.style(7.., |t| t.foreground_style(RED));
        text.style(..2, |t| t.bold());
        text.style(backwards_from..backwards_to, |t| t.foreground_style(YELLOW));
        text.style(40..50, |t| t.foreground_style(YELLOW));
        text.replace(40..50, Text::new("nothing"));
    });
    let runs = glyph_runs(&clip(&commands(&mut window)));

    // "h" in bold, "\u{e9}llo " in the regular face, "wor" in red.
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(runs[2].solid_color(), Some(RED));
    assert_eq!(runs[2].glyphs.len(), 3);
}

#[test]
fn a_format_that_throws_leaves_the_text_as_it_is_and_is_reported() {
    begin_app_errors();

    let content = State::new("hello world".to_owned());
    let mut window = field_with(&content, |_| panic!("the app's format"));
    let runs = glyph_runs(&clip(&commands(&mut window)));

    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].glyphs.len(), 10);

    let reports: Rc<RefCell<Vec<(String, AppCode)>>> = Rc::default();
    let sink = reports.clone();

    handle_app_errors(&mut |exception, code| {
        sink.borrow_mut().push((exception.message(), code));

        ErrorAction::Resume
    });
    end_app_errors();

    // Once for the text, however many times it was shaped.
    assert_eq!(
        *reports.borrow(),
        [("the app's format".to_owned(), AppCode::Callback)]
    );
}

#[test]
fn a_secure_field_is_never_formatted() {
    let asked = Rc::new(Cell::new(0));
    let counted = asked.clone();
    let content = State::new("hunter2".to_owned());
    let mut window = Window::sized(
        TextField::new("Password", content)
            .secure(true)
            .format(move |text| {
                counted.set(counted.get() + 1);
                text.style(0..3, |t| t.foreground_style(RED));
            })
            .into_view()
            .frame(180.0, 32.0),
        200.0,
        60.0,
    );
    let runs = glyph_runs(&clip(&commands(&mut window)));

    assert_eq!(asked.get(), 0);
    assert_eq!(runs.len(), 1);
}

#[test]
fn what_an_input_method_composes_moves_the_styles_after_it() {
    let content = State::new("abcd".to_owned());
    let mut window = field_with(&content, |text| {
        text.style(2..4, |t| t.foreground_style(RED));
    });

    // The caret between "ab" and "cd".
    window.click(100.0, 16.0);

    for key in [Key::Home, Key::Right, Key::Right] {
        window.events.key(KeyEvent::new(KeyKind::Down, key));
        window.frame();
    }

    window.events.text_input(&TextInputEvent::Composition {
        text: "XY".to_owned(),
        cursor: 2,
    });
    window.frame();

    let runs = glyph_runs(&clip(&commands(&mut window)));

    // "abXY" in the colour of the text, and the part, which began at the caret, after it.
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(runs[0].glyphs.len(), 4);
    assert_eq!(
        (runs[1].glyphs.len(), runs[1].solid_color()),
        (2, Some(RED))
    );
}

/// A mention in the text of a field, in the place of which there is a view.
const MENTION: &str = "see <@7> now";
/// How wide that is.
const PILL: f32 = 24.0;

fn mention(text: &TextFormat) {
    for (at, id) in text.match_indices("<@7>") {
        text.replace(at..at + id.len(), Rectangle.fill(RED).frame(PILL, 14.0));
    }
}

/// Where the pills are drawn.
fn pills(clip: &Clip) -> Vec<Rect> {
    clip.children
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) if rect.fill == ShapeStyle::Color(RED) => Some(rect.rect),
            _ => None,
        })
        .collect()
}

/// A field with a mention, focused, with the caret at the start.
fn field_with_a_mention(text: &State<String>) -> Window {
    let mut window = field_with(text, mention);

    window.click(100.0, 16.0);
    key(&mut window, Key::Home);

    window
}

fn key(window: &mut Window, key: Key) {
    window.events.key(KeyEvent::new(KeyKind::Down, key));
    window.frame();
}

fn keys(window: &mut Window, key_: Key, times: usize) {
    for _ in 0..times {
        key(window, key_);
    }
}

#[test]
fn a_view_is_shown_in_the_place_of_the_text_it_replaces() {
    let content = State::new(MENTION.to_owned());
    let mut window = field_with(&content, mention);
    let inside = clip(&commands(&mut window));
    let runs = glyph_runs(&inside);
    let counts: Vec<usize> = runs.iter().map(|run| run.glyphs.len()).collect();
    let pills = pills(&inside);

    // "see now" without its spaces, and not the four letters of the markup.
    assert_eq!(counts, [6], "{runs:?}");
    assert_eq!((pills.len(), pills[0].width), (1, PILL));

    let after = runs[0].glyphs[3].x;

    assert!(pills[0].x > runs[0].glyphs[2].x && pills[0].max_x() < after);
    assert!(after - pills[0].max_x() < 6.0);
    assert_eq!(content.get(), MENTION);
}

#[test]
fn the_caret_goes_around_a_view_and_text_typed_there_is_before_or_after_it() {
    let content = State::new(MENTION.to_owned());
    let mut window = field_with_a_mention(&content);

    keys(&mut window, Key::Right, 5);
    type_(&mut window, "X");

    assert_eq!(content.get(), "see <@7>X now");

    keys(&mut window, Key::Left, 2);
    type_(&mut window, "Y");

    assert_eq!(content.get(), "see Y<@7>X now");
}

#[test]
fn backspace_and_delete_take_all_that_a_view_is_in_the_place_of() {
    let content = State::new(MENTION.to_owned());
    let mut window = field_with_a_mention(&content);

    keys(&mut window, Key::Right, 5);
    key(&mut window, Key::Backspace);

    assert_eq!(content.get(), "see  now");

    let content = State::new(MENTION.to_owned());
    let mut window = field_with_a_mention(&content);

    keys(&mut window, Key::Right, 4);
    key(&mut window, Key::Delete);

    assert_eq!(content.get(), "see  now");
}

#[test]
fn a_press_on_a_view_puts_the_caret_before_or_after_it_and_never_inside() {
    let content = State::new(MENTION.to_owned());
    let mut window = field_with(&content, mention);

    // Wherever the view is on the screen, the text is typed at one of its ends.
    for x in (20..60).step_by(4) {
        content.set(MENTION.to_owned());
        window.click(x as f32, 16.0);
        type_(&mut window, "Q");

        let typed = content.get();

        assert!(typed.contains("<@7>"), "{typed:?} from a press at {x}");
    }
}

#[test]
fn a_view_that_is_gone_with_the_text_it_replaced_leaves_the_rest_as_it_was() {
    let content = State::new(MENTION.to_owned());
    let mut window = field_with(&content, mention);

    commands(&mut window);
    content.set("see now".to_owned());

    let inside = clip(&commands(&mut window));
    let runs = glyph_runs(&inside);

    assert_eq!(runs.iter().map(|run| run.glyphs.len()).sum::<usize>(), 6);
    assert!(pills(&inside).is_empty());
}

fn caret(clip: &Clip) -> Rect {
    clip.children
        .iter()
        .find_map(|command| match command {
            Command::Rect(rect) if (rect.rect.width - 1.5).abs() < 0.01 => Some(rect.rect),
            _ => None,
        })
        .expect("the caret is drawn")
}

#[test]
fn the_caret_after_a_view_is_drawn_right_after_it() {
    let content = State::new(MENTION.to_owned());
    let mut window = field_with_a_mention(&content);

    keys(&mut window, Key::Right, 5);

    let drawn = clip(&commands(&mut window));
    let (pill, caret) = (pills(&drawn)[0], caret(&drawn));

    // And not after the space that follows it.
    assert!(
        (caret.x - pill.max_x()).abs() < 1.0,
        "caret at {caret:?}, view at {pill:?}"
    );
}

#[test]
fn what_is_copied_of_a_view_is_the_text_it_is_in_the_place_of() {
    let content = State::new(MENTION.to_owned());
    let mut window = field_with_a_mention(&content);

    let command = elg_platform::Modifiers {
        super_key: cfg!(target_os = "macos"),
        control: !cfg!(target_os = "macos"),
        ..Default::default()
    };

    window.press_with(Key::Letter('A'), command);
    window.press_with(Key::Letter('C'), command);
    window.frame();

    assert_eq!(window.clipboard().written(), [MENTION]);
}

#[test]
fn a_selection_is_under_the_text_and_over_the_views_in_it() {
    let content = State::new(MENTION.to_owned());
    let mut window = field_with_a_mention(&content);

    for _ in 0..MENTION.len() {
        let mut event = KeyEvent::new(KeyKind::Down, Key::Right);

        event.modifiers.shift = true;
        window.events.key(event);
        window.frame();
    }

    let inside = clip(&commands(&mut window));
    let pill = pills(&inside)[0];
    let place = |found: &dyn Fn(&Command) -> bool| {
        inside.children.iter().position(found).expect("it is drawn")
    };
    let text = place(&|command| matches!(command, Command::Glyphs(_)));
    let view = place(
        &|command| matches!(command, Command::Rect(rect) if rect.fill == ShapeStyle::Color(RED)),
    );
    let selected: Vec<(usize, Rect)> = inside
        .children
        .iter()
        .enumerate()
        .filter_map(|(at, command)| match command {
            Command::Rect(rect) if rect.fill != ShapeStyle::Color(RED) => Some((at, rect.rect)),
            _ => None,
        })
        .collect();

    // Before the pill, after it, and over it; none over another.
    assert_eq!(selected.len(), 3, "{selected:?}");
    assert!(selected[0].0 < text && selected[1].0 < text && selected[2].0 > view);
    assert!((selected[2].1.x - pill.x).abs() < 0.1);
    assert!((selected[0].1.max_x() - pill.x).abs() < 0.1);
    assert!((selected[1].1.x - pill.max_x()).abs() < 0.1);
}

fn area_with(text: &State<String>, format: impl Fn(&TextFormat) + 'static) -> Window {
    Window::sized(
        TextArea::new("Notes", *text)
            .format(format)
            .into_view()
            .frame(120.0, 60.0),
        120.0,
        60.0,
    )
}

/// A red square `side` points across in the place of each "#".
fn squares(side: f32) -> impl Fn(&TextFormat) + 'static {
    move |text| {
        for (at, mark) in text.match_indices('#') {
            text.replace(at..at + mark.len(), Rectangle.fill(RED).frame(side, side));
        }
    }
}

#[test]
fn the_view_in_an_area_wraps_with_the_text_and_makes_its_line_higher() {
    let content = State::new("one two three # four".to_owned());
    let mut window = area_with(&content, squares(30.0));
    let inside = clip(&commands(&mut window));
    let square = pills(&inside)[0];
    let mut lines: Vec<f32> = glyph_runs(&inside)
        .iter()
        .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.y))
        .collect();

    lines.dedup();

    assert_eq!(lines.len(), 2, "{lines:?}");
    // The lines are further apart than two lines of text, and the text is in the middle of the second.
    assert!(lines[1] - lines[0] > 22.0, "{lines:?}");
    assert!(square.y > lines[0] && lines[1] > square.y && lines[1] < square.max_y());
}

#[test]
fn a_press_under_a_higher_line_is_on_the_line_that_is_there() {
    let content = State::new("a # b\ncd".to_owned());
    let mut window = area_with(&content, squares(30.0));
    let inside = clip(&commands(&mut window));
    let second = glyph_runs(&inside)
        .iter()
        .flat_map(|run| run.glyphs.iter().map(|glyph| (glyph.x, glyph.y)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();

    window.click(second.0 + 40.0, second.1 - 4.0);
    type_(&mut window, "!");

    assert_eq!(content.get(), "a # b\ncd!");
}

#[test]
fn the_views_in_an_area_move_with_its_text_when_it_is_scrolled() {
    let content = State::new("#\n2\n3\n4\n5\n6\n7".to_owned());
    let mut window = area_with(&content, squares(14.0));
    let before = pills(&clip(&commands(&mut window)))[0];

    // It is at its end, where the caret is.
    window.scroll(60.0, 30.0, 0.0, -10.0);

    let after = pills(&clip(&commands(&mut window)))[0];

    assert!(
        (after.y - before.y - 10.0).abs() < 0.1,
        "{before:?} {after:?}"
    );
}

#[test]
fn a_view_in_an_input_hears_the_press_on_it_before_the_input_does() {
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let content = State::new("see # now".to_owned());
    let mut window = field_with(&content, move |text| {
        for (at, mark) in text.match_indices('#') {
            let counted = counted.clone();

            text.replace(
                at..at + mark.len(),
                Rectangle
                    .fill(RED)
                    .frame(PILL, 14.0)
                    .on_click(move |_| counted.set(counted.get() + 1)),
            );
        }
    });
    let pill = pills(&clip(&commands(&mut window)))[0];

    window.click(pill.x + pill.width / 2.0, pill.y + pill.height / 2.0);
    window.frame();

    assert_eq!(clicks.get(), 1);

    window.click(pill.max_x() + 20.0, pill.y + 4.0);
    window.frame();

    assert_eq!(clicks.get(), 1);
}

#[test]
fn the_view_a_typed_text_makes_is_there_in_the_next_frame() {
    let content = State::new(String::new());
    let mut window = field_with(&content, mention);

    window.click(100.0, 16.0);
    type_(&mut window, "<@7");

    assert!(pills(&clip(&commands(&mut window))).is_empty());

    type_(&mut window, ">");

    let inside = clip(&commands(&mut window));

    assert_eq!(pills(&inside).len(), 1);
    assert!((caret(&inside).x - pills(&inside)[0].max_x()).abs() < 1.0);
}

#[test]
fn a_format_that_reads_state_runs_again_when_it_changes() {
    let query = State::new("a".to_owned());
    let content = State::new("a b".to_owned());
    let mut window = field_with(&content, move |text| {
        for (at, found) in text.match_indices(&query.get()) {
            text.style(at..at + found.len(), |t| t.highlight(YELLOW));
        }
    });
    let before = backgrounds(&clip(&commands(&mut window)));

    query.set("b".to_owned());

    let after = backgrounds(&clip(&commands(&mut window)));

    assert_eq!((before.len(), after.len()), (1, 1));
    assert!(after[0].rect.x > before[0].rect.x);
}

#[test]
fn the_lines_of_an_input_are_as_high_as_the_app_says() {
    let text = State::new("one\ntwo\nthree".to_owned());
    let height = State::new(30.0_f32);
    let mut window = Window::sized(
        TextArea::new("Notes", text).into_view().line_height(height),
        200.0,
        200.0,
    );
    let tops = |window: &mut Window| {
        let runs = glyph_runs(&clip(&commands(window)));
        let mut tops = runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.y))
            .collect::<Vec<_>>();

        tops.dedup();

        tops
    };
    let high = tops(&mut window);

    assert_eq!(high.len(), 3);
    assert_eq!([high[1] - high[0], high[2] - high[1]], [30.0, 30.0]);

    height.set(24.0);

    let low = tops(&mut window);

    assert_eq!([low[1] - low[0], low[2] - low[1]], [24.0, 24.0]);
}
