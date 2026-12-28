//! A text with others in it, with links and with views: laid out, drawn, pressed, selected and read as
//! one. The numbers are those of the C++ golden list `styled text: background, underline and
//! strikethrough runs`, drawn with the same checked-in test font, except where the test says.

mod common;

use common::{Window, environment_with_fonts, test_fonts};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{State, flush_effects};
use elg_render::display::{Command, GlyphRun, RectCommand};
use elg_ui::{
    AccessNode, AccessRole, AccessTree, EnvironmentValues, EventExt, Font, HStack, IntoView,
    LayoutExt, LifecycleExt, Link, LinkConfiguration, LinkStyle, Mount, PlainLinkStyle,
    PointerStyle, ShapeExt, Text, TextExt, TextFormat, ThemeColor, TreeRef, View, Weight,
    build_accessibility_tree,
};
use std::cell::{Cell, RefCell};
use std::ops::Bound;
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

struct Shown {
    tree: TreeRef,
    mount: Mount,
}

impl Shown {
    fn new(view: &View, environment: EnvironmentValues) -> Self {
        let tree = TreeRef::new();
        let mount = Mount::new(&tree, view, environment);

        Self { tree, mount }
    }

    fn size(&self, width: Option<f32>) -> Size {
        self.tree.size_that_fits(
            self.mount.root(),
            ProposedSize {
                width,
                height: None,
            },
        )
    }

    fn commands(&self, width: Option<f32>) -> Vec<Command> {
        let proposal = ProposedSize {
            width,
            height: None,
        };

        self.tree.size_that_fits(self.mount.root(), proposal);
        self.tree
            .place(self.mount.root(), Point::default(), proposal);

        self.tree.paint(self.mount.root(), 1.0).commands
    }
}

fn rects(commands: &[Command]) -> Vec<&RectCommand> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect),
            _ => None,
        })
        .collect()
}

fn glyph_runs(commands: &[Command]) -> Vec<&GlyphRun> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Glyphs(run) => Some(run),
            _ => None,
        })
        .collect()
}

const YELLOW: Color = Color::new(1.0, 214.0 / 255.0, 10.0 / 255.0, 1.0);

/// The runs of the golden scene.
fn golden() -> View {
    Text::new("Plain ")
        .child(Text::new("marked").highlight(YELLOW))
        .child(Text::new(" underlined").underline(true))
        .child(Text::new(" struck").strikethrough(true))
        .child(Text::new(" bold").bold())
        .into_view()
        .frame(190.0, 50.0)
}

/// A text that is made of others.
fn written<const N: usize>(texts: [&'static str; N]) -> Text {
    Text::new("").children(texts.map(Text::new))
}

fn has_rect(rects: &[&RectCommand], at: (f32, f32, f32, f32)) -> bool {
    rects.iter().any(|rect| {
        near(rect.rect.x, at.0)
            && near(rect.rect.y, at.1)
            && near(rect.rect.width, at.2)
            && near(rect.rect.height, at.3)
    })
}

#[test]
fn the_background_and_the_lines_are_where_the_c_plus_plus_golden_list_has_them() {
    let environment = environment_with_fonts();
    let primary = environment.color(ThemeColor::Primary);
    let shown = Shown::new(&golden(), environment);
    let commands = shown.commands(Some(190.0));
    let rects = rects(&commands);

    // The background of "marked", with its corners of radius 3.
    let background = rects
        .iter()
        .find(|rect| rect.fill == ShapeStyle::Color(YELLOW))
        .expect("a background");

    assert!(has_rect(&rects, (44.528, 5.570, 58.330, 18.430)));
    assert_eq!(background.radii, elg_geometry::CornerRadii::all(3.0));

    // The underline of " underlined", and the line through " struck" on the second line, in the
    // colour of the text.
    assert!(has_rect(&rects, (100.858, 23.0, 81.015, 1.0)));
    assert!(has_rect(&rects, (8.128, 36.0, 43.275, 1.0)));

    for line in rects.iter().filter(|rect| rect.rect.height == 1.0) {
        assert_eq!(line.fill, ShapeStyle::Color(primary));
    }

    // The C++ list has a fourth rectangle, 3.9 points wide at (181.873, 16): the line through the
    // space of " struck" that hangs at the end of the first line. Here it is not drawn.
    assert_eq!(rects.len(), 3, "{rects:?}");
}

#[test]
fn the_decorations_are_drawn_before_the_glyphs_and_the_backgrounds_before_the_lines() {
    let shown = Shown::new(&golden(), environment_with_fonts());
    let commands = shown.commands(Some(190.0));
    let first_glyphs = commands
        .iter()
        .position(|command| matches!(command, Command::Glyphs(_)))
        .expect("glyphs");
    let background = commands
        .iter()
        .position(|command| matches!(command, Command::Rect(rect) if rect.rect.height > 2.0))
        .expect("a background");
    let line = commands
        .iter()
        .position(|command| matches!(command, Command::Rect(rect) if rect.rect.height == 1.0))
        .expect("a line");

    assert!(background < line && line < first_glyphs);
}

#[test]
fn a_run_in_a_weight_or_a_colour_is_drawn_in_that_face_and_that_colour() {
    let environment = environment_with_fonts();
    let primary = environment.color(ThemeColor::Primary);
    let red = Color::new(1.0, 0.0, 0.0, 1.0);
    let view = Text::new("plain ")
        .child(Text::new("bold ").bold())
        .child(Text::new("red").foreground_style(red))
        .into_view();
    let commands = Shown::new(&view, environment).commands(None);
    let runs = glyph_runs(&commands);

    // Regular in the colour of the text, bold in the colour of the text, regular in red.
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_ne!(runs[0].font, runs[1].font);
    assert_eq!(runs[0].solid_color(), Some(primary));
    assert_eq!(runs[1].solid_color(), Some(primary));
    assert_eq!(runs[2].solid_color(), Some(red));
    assert_eq!(runs[2].font, runs[0].font);
}

#[test]
fn a_text_in_a_text_wraps_in_the_middle_and_is_marked_on_each_line_it_is_on() {
    let environment = environment_with_fonts();
    let view = Text::new("aaa ")
        .child(Text::new("bbb ccc").highlight(YELLOW))
        .into_view();
    let one_line = Shown::new(&view, environment.clone()).size(None);
    // Room for "aaa bbb", not for the whole.
    let width = one_line.width - 18.0;
    let shown = Shown::new(&view, environment);

    assert!(near(shown.size(Some(width)).height, one_line.height * 2.0));

    let commands = shown.commands(Some(width));
    let marked = rects(&commands);

    assert_eq!(marked.len(), 2, "{marked:?}");
    assert!(marked[0].rect.y < one_line.height && marked[0].rect.x > 20.0);
    assert!(marked[1].rect.y > one_line.height && marked[1].rect.x < 1.0);
}

#[test]
fn a_new_line_in_a_run_starts_a_paragraph() {
    let environment = environment_with_fonts();
    let one = Shown::new(&written(["a b"]).into_view(), environment.clone()).size(None);
    let two = Shown::new(&written(["a\nb"]).into_view(), environment).size(None);

    assert!(near(two.height, 2.0 * one.height), "{one:?} {two:?}");
}

#[test]
fn the_font_and_the_colour_come_from_the_environment_of_the_view() {
    let environment = environment_with_fonts();
    let green = Color::new(0.0, 1.0, 0.0, 1.0);
    let plain = written(["Save"]).into_view();
    let bigger = written(["Save"])
        .into_view()
        .font(Font::platform(30.0, Weight::Regular));
    let coloured = written(["Save"]).into_view().foreground_style(green);

    let size = |view: &View| Shown::new(view, environment.clone()).size(None);

    assert!(near(size(&plain).height, 20.43));
    assert!(near(size(&bigger).height, 40.86));

    let commands = Shown::new(&coloured, environment).commands(None);

    assert_eq!(glyph_runs(&commands)[0].solid_color(), Some(green));
}

#[test]
fn a_change_of_the_font_makes_the_text_lay_out_again() {
    let font = State::new(Font::platform(15.0, Weight::Regular));
    let view = written(["Save"]).into_view().font(font);
    let shown = Shown::new(&view, environment_with_fonts());

    assert!(near(shown.size(None).height, 20.43));

    font.set(Font::platform(30.0, Weight::Regular));
    flush_effects();

    assert!(near(shown.size(None).height, 40.86));
}

fn tree_of(window: &Window) -> AccessTree {
    build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(100.0, 100.0),
        window.focus.focused(),
    )
}

fn labels(tree: &AccessTree) -> Vec<&AccessNode> {
    tree.nodes
        .iter()
        .filter(|node| node.info.role == AccessRole::Label)
        .collect()
}

#[test]
fn a_screen_reader_reads_the_text_of_all_the_runs_and_nothing_where_there_is_none() {
    let window = Window::fill(Text::new("Hello, ").child(Text::new("world").bold()));
    let tree = tree_of(&window);
    let labels = labels(&tree);

    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].info.label, "Hello, world");

    let empty = Window::fill(written([""]));

    assert!(labels_of(&empty).is_empty());
}

fn labels_of(window: &Window) -> Vec<String> {
    let tree = tree_of(window);

    labels(&tree)
        .iter()
        .map(|node| node.info.label.clone())
        .collect()
}

type Log = Rc<RefCell<Vec<&'static str>>>;

fn says(log: &Log, what: &'static str) -> impl FnMut() + 'static {
    let log = log.clone();

    move || log.borrow_mut().push(what)
}

/// Two links and a text, in a window wide enough for them on one line. The first link is about 65 points
/// across, the second begins after it.
fn linked(log: &Log) -> Window {
    Window::sized(
        Text::new("")
            .child(Link::new("aaaaaaaa", says(log, "first")))
            .child(Link::new("bbbbbbbb", says(log, "second")))
            .child(Text::new("cc")),
        400.0,
        100.0,
    )
}

#[test]
fn a_press_and_a_release_on_a_link_in_a_text_opens_it() {
    let log = Log::default();
    let mut window = linked(&log);

    window.click(20.0, 10.0);
    window.click(100.0, 10.0);

    assert_eq!(*log.borrow(), ["first", "second"]);
}

#[test]
fn a_press_on_one_link_and_a_release_on_another_or_on_none_opens_none() {
    let log = Log::default();
    let mut window = linked(&log);

    window.move_to(20.0, 10.0);
    window.down(20.0, 10.0);
    window.up(100.0, 10.0);

    window.move_to(100.0, 10.0);
    window.down(100.0, 10.0);
    window.up(300.0, 10.0);

    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
}

#[test]
fn a_press_beside_a_link_does_nothing_and_goes_to_the_view_around_the_text() {
    let log = Log::default();
    let outer = log.clone();
    let mut window = Window::sized(
        Text::new("")
            .child(Link::new("aaaaaaaa", says(&log, "link")))
            .child(Text::new("cc"))
            .into_view()
            .on_click(move |_| outer.borrow_mut().push("around")),
        400.0,
        100.0,
    );

    window.click(20.0, 10.0);
    window.click(75.0, 10.0);

    assert_eq!(*log.borrow(), ["link", "around"]);
}

#[test]
fn a_link_wraps_with_the_words_around_it_and_is_pressed_on_each_line_and_not_between() {
    let log = Log::default();
    let outer = log.clone();
    let text = Text::new("aaa bbb ")
        .child(Link::new("ccc ddd", says(&log, "link")))
        .child(Text::new(" eee fff"));
    let width = 90.0;
    let mut window = Window::sized(
        text.into_view()
            .on_click(move |_| outer.borrow_mut().push("around"))
            .frame_flexible(elg_ui::FlexibleFrameOptions::default().max_width(width)),
        width,
        100.0,
    );
    let link = window.find(AccessRole::Link, "ccc ddd").expect("a link");

    // "aaa bbb ccc" has room on the first line: the link is on two.
    assert!(link.bounds.height > 30.0, "{:?}", link.bounds);

    let (top, bottom) = (link.bounds.y + 8.0, link.bounds.max_y() - 8.0);

    window.click(link.bounds.max_x() - 4.0, top);
    window.click(link.bounds.x + 4.0, bottom);
    // Beside it on both lines, inside the rectangle around it.
    window.click(link.bounds.x + 4.0, top);
    window.click(link.bounds.max_x() - 4.0, bottom);

    assert_eq!(*log.borrow(), ["link", "link", "around", "around"]);
}

#[test]
fn a_link_is_as_high_as_its_own_letters_on_a_line_that_something_makes_higher() {
    let log = Log::default();
    let height = |text: Text| {
        let window = Window::sized(text, 400.0, 100.0);

        window
            .find(AccessRole::Link, "link")
            .expect("a link")
            .bounds
    };
    let alone = height(Text::new("a ").child(Link::new("link", says(&log, "link"))));
    let beside = height(
        Text::new("a ")
            .child(Link::new("link", says(&log, "link")))
            .child(Text::new(" big").font(Font::inter(40.0, 400_u16))),
    );

    assert!(near(beside.height, alone.height), "{beside:?} {alone:?}");
    // It stands on the line with the big letters.
    assert!(beside.y > alone.y + 10.0, "{beside:?} {alone:?}");
}

#[test]
fn a_link_in_a_text_is_in_the_tint_and_underlined_with_the_letters_while_the_pointer_is_over_it() {
    let log = Log::default();
    let mut window = linked(&log);
    let tint = environment_with_fonts().color(ThemeColor::Accent);
    let lines = |window: &mut Window| {
        window.frame();
        window.relayout();

        let commands = window.tree.paint(window.root, 1.0).commands;
        let runs: Vec<Option<Color>> = glyph_runs(&commands)
            .iter()
            .map(|run| run.solid_color())
            .collect();

        assert_eq!(runs[0], Some(tint));

        rects(&commands)
            .iter()
            .map(|rect| rect.rect)
            .collect::<Vec<Rect>>()
    };

    assert!(lines(&mut window).is_empty());

    window.move_to(20.0, 10.0);

    let line = lines(&mut window);

    assert_eq!(line.len(), 1, "{line:?}");
    assert!(
        near(line[0].x, 0.0) && near(line[0].height, 1.0),
        "{line:?}"
    );
}

#[test]
fn a_link_in_a_text_is_reached_with_the_keyboard_and_read_as_a_link() {
    let log = Log::default();
    let mut window = Window::sized(
        Text::new("See ")
            .child(Link::new("the output", says(&log, "opened")))
            .child(Text::new(" of it.")),
        400.0,
        100.0,
    );

    assert_eq!(labels_of(&window), ["See the output of it."]);

    let link = window
        .find(AccessRole::Link, "the output")
        .expect("the link is there itself");

    assert!(link.info.can_click && link.info.can_focus);

    window.press(elg_platform::Key::Tab);
    window.frame();
    window.press(elg_platform::Key::Enter);
    window.frame();

    assert_eq!(*log.borrow(), ["opened"]);
}

#[test]
fn a_link_is_read_with_the_names_of_the_views_in_it_also_after_it_was_only_measured_again() {
    let label = Text::new("Ask ")
        .child(
            HStack::new()
                .child(Text::new("@ada"))
                .into_view()
                .padding(4.0),
        )
        .child(Text::new(" too"));
    let window = Window::sized(
        Text::new("See, or ")
            .child(Link::new(label.into_view(), || {}))
            .child(Text::new(".")),
        400.0,
        100.0,
    );

    assert_eq!(labels_of(&window), ["See, or Ask @ada too."]);
    assert!(window.find(AccessRole::Link, "Ask @ada too").is_some());

    window.tree.size_that_fits(
        window.root,
        ProposedSize {
            width: Some(123.0),
            height: None,
        },
    );

    assert!(window.find(AccessRole::Link, "Ask @ada too").is_some());
}

#[test]
fn a_link_whose_style_adds_something_around_it_is_one_piece() {
    struct Boxed;

    impl elg_ui::LinkStyle for Boxed {
        fn make_body(&self, link: elg_ui::LinkConfiguration) -> View {
            assert!(link.is_in_text());

            link.label().padding(4.0)
        }
    }

    let log = Log::default();
    let size = |link: Link| {
        Shown::new(
            &Text::new("a ").child(link).into_view(),
            environment_with_fonts(),
        )
        .size(None)
    };
    let plain = size(Link::new("bbb ccc", says(&log, "")).style(PlainLinkStyle));
    let boxed = size(Link::new("bbb ccc", says(&log, "")).style(Boxed));

    assert!(near(boxed.width, plain.width + 8.0), "{plain:?} {boxed:?}");
    assert!(near(boxed.height, plain.height + 8.0));
}

const RED: Color = Color::new(1.0, 0.0, 0.0, 1.0);

/// "ab ", a red square `side` points across, and " cd".
fn with_square(side: f32) -> Text {
    Text::new("ab ")
        .child(elg_ui::Rectangle.fill(RED).frame(side, side))
        .child(Text::new(" cd"))
}

/// The rectangles in red that were painted.
fn reds(commands: &[Command]) -> Vec<Rect> {
    rects(commands)
        .iter()
        .filter(|rect| rect.fill == ShapeStyle::Color(RED))
        .map(|rect| rect.rect)
        .collect()
}

#[test]
fn a_view_in_a_text_has_its_own_size_in_the_middle_of_the_line() {
    let shown = Shown::new(&with_square(12.0).into_view(), environment_with_fonts());
    let commands = shown.commands(None);
    let red = reds(&commands);
    let library = test_fonts().library().clone();
    let font = test_fonts()
        .resolve(&Font::platform(15.0, Weight::Regular))
        .unwrap();
    let before = library.shape(font, "ab ", 15.0).unwrap().width();
    let line = shown.size(None).height;

    assert_eq!(red.len(), 1, "{commands:?}");
    assert!(near(red[0].x, before), "{:?}", red[0]);
    assert!(near(red[0].width, 12.0) && near(red[0].height, 12.0));
    assert!(
        near(red[0].y, (line - 12.0) / 2.0),
        "{:?} in {line}",
        red[0]
    );
}

#[test]
fn a_view_that_is_higher_than_the_line_makes_room_for_itself_in_that_line_only() {
    let environment = environment_with_fonts();
    let line = Shown::new(&Text::new("a").into_view(), environment.clone())
        .size(None)
        .height;
    let view = Text::new("one\n")
        .child(with_square(40.0))
        .child(Text::new("\nthree"))
        .into_view();
    let shown = Shown::new(&view, environment);
    let red = reds(&shown.commands(None));

    assert!(near(shown.size(None).height, 2.0 * line + 40.0));
    assert!(near(red[0].y, line), "{:?}", red[0]);
}

#[test]
fn a_view_with_a_text_in_it_has_it_on_the_line_of_the_text_around() {
    let view = Text::new("ab ")
        .child(
            HStack::new()
                .child(Text::new("cd").foreground_style(RED))
                .into_view()
                .padding(6.0),
        )
        .into_view();
    let commands = Shown::new(&view, environment_with_fonts()).commands(None);
    let runs = glyph_runs(&commands);

    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].solid_color(), Some(RED));
    assert!(near(runs[0].glyphs[0].y, runs[1].glyphs[0].y), "{runs:?}");
}

#[test]
fn a_view_goes_where_the_text_wraps_and_is_drawn_after_the_text() {
    let shown = Shown::new(&with_square(18.0).into_view(), environment_with_fonts());
    let line = shown.size(None).height;
    // Room for "ab " and not for the square after it.
    let commands = shown.commands(Some(35.0));
    let red = reds(&commands);

    assert_eq!(red.len(), 1);
    assert!(red[0].y > line, "{:?}", red[0]);

    let last_glyphs = commands
        .iter()
        .rposition(|command| matches!(command, Command::Glyphs(_)))
        .unwrap();
    let square = commands
        .iter()
        .position(
            |command| matches!(command, Command::Rect(rect) if rect.fill == ShapeStyle::Color(RED)),
        )
        .unwrap();

    assert!(last_glyphs < square);
}

#[test]
fn a_view_that_a_line_limit_cuts_off_is_not_drawn_and_takes_no_press() {
    let log = Log::default();
    let clicked = log.clone();
    let text = Text::new("one\ntwo\n").child(
        elg_ui::Rectangle
            .fill(RED)
            .frame(12.0, 12.0)
            .on_click(move |_| clicked.borrow_mut().push("square")),
    );
    let mut window = Window::sized(text.line_limit(2_usize), 200.0, 100.0);

    assert!(reds(&window.tree.paint(window.root, 1.0).commands).is_empty());

    for y in [6.0, 26.0, 46.0] {
        window.click(6.0, y);
    }

    assert!(log.borrow().is_empty());
}

#[test]
fn a_press_on_a_view_in_a_text_is_the_views() {
    let log = Log::default();
    let (clicked, outer) = (log.clone(), log.clone());
    let mut window = Window::sized(
        Text::new("ab ")
            .child(
                elg_ui::Rectangle
                    .fill(RED)
                    .frame(18.0, 18.0)
                    .on_click(move |_| clicked.borrow_mut().push("square")),
            )
            .into_view()
            .on_click(move |_| outer.borrow_mut().push("text")),
        400.0,
        100.0,
    );

    // The square begins after "ab " (about 25 points).
    window.click(35.0, 10.0);
    window.click(10.0, 10.0);

    assert_eq!(*log.borrow(), ["square", "text"]);
}

#[test]
fn what_a_text_in_a_text_does_not_say_is_said_by_the_text_around_it() {
    let environment = environment_with_fonts();
    let view = Text::new("")
        .child(Text::new("a "))
        .child(Text::new("b ").foreground_style(YELLOW))
        .child(Text::new("c").font(Font::platform(30.0, Weight::Regular)))
        .bold()
        .foreground_style(RED)
        .into_view();
    let commands = Shown::new(&view, environment).commands(None);
    let runs = glyph_runs(&commands);
    let bold = test_fonts()
        .resolve(&Font::platform(15.0, Weight::Bold))
        .unwrap();

    assert_eq!(runs.len(), 3);
    assert_eq!(runs[0].font, bold);
    assert_eq!(runs[0].solid_color(), Some(RED));
    assert_eq!(runs[1].font, bold);
    assert_eq!(runs[1].solid_color(), Some(YELLOW));
    // A font of its own takes the place of all of the font of the text around it.
    assert_ne!(runs[2].font, bold);
    assert!(near(runs[2].size, 30.0), "{}", runs[2].size);
}

#[test]
fn a_change_in_a_text_in_a_text_lays_the_whole_out_again() {
    let name = State::new("a".to_owned());
    let view = Text::new("by ")
        .child(Text::new(name))
        .child(Text::new("."))
        .into_view();
    let shown = Shown::new(&view, environment_with_fonts());
    let before = shown.size(None).width;

    name.set("somebody".to_owned());
    flush_effects();

    assert!(shown.size(None).width > before + 30.0);
}

fn copied(text: Text) -> Option<String> {
    let mut window = Window::sized(text.selectable(true), 400.0, 100.0);

    window.move_to(2.0, 10.0);
    window.down(2.0, 10.0);
    window.up(2.0, 10.0);
    window.focus.selection().select_all();

    window.focus.selection().copy_text()
}

#[test]
fn a_text_with_links_and_views_in_it_is_selected_and_copied_as_one() {
    let text = Text::new("Build ")
        .child(Text::new("passed").bold())
        .child(Text::new(" by "))
        .child(
            HStack::new()
                .child(Text::new("@ada"))
                .into_view()
                .padding(4.0),
        )
        .child(Text::new(". "))
        .child(Link::new("Output", || {}));

    assert_eq!(
        copied(text).as_deref(),
        Some("Build passed by @ada. Output")
    );
}

#[test]
fn a_selection_is_under_the_text_and_over_the_views_in_it() {
    let mut window = Window::sized(with_square(12.0).selectable(true), 400.0, 100.0);

    window.click(2.0, 10.0);
    window.focus.selection().select_all();

    let commands = window.tree.paint(window.root, 1.0).commands;
    let square = reds(&commands)[0];
    let place = |found: &dyn Fn(&Command) -> bool| commands.iter().position(found).unwrap();
    let text = place(&|command| matches!(command, Command::Glyphs(_)));
    let selected: Vec<(usize, Rect)> = commands
        .iter()
        .enumerate()
        .filter_map(|(at, command)| match command {
            Command::Rect(rect) if rect.fill != ShapeStyle::Color(RED) => Some((at, rect.rect)),
            _ => None,
        })
        .collect();

    // Before the square, after it, and over it.
    assert_eq!(selected.len(), 3, "{selected:?}");
    assert!(selected[0].0 < text && selected[1].0 < text);
    assert_eq!(selected[2].0, commands.len() - 1);
    assert!(near(selected[2].1.x, square.x) && near(selected[2].1.width, square.width));
}

#[test]
fn a_screen_reader_is_told_a_view_in_its_place_and_not_a_second_time() {
    let window = Window::sized(
        Text::new("Build by ")
            .child(
                HStack::new()
                    .child(Text::new("@ada"))
                    .into_view()
                    .padding(4.0),
            )
            .child(Text::new(".")),
        400.0,
        100.0,
    );

    assert_eq!(labels_of(&window), ["Build by @ada."]);
}

// --- Lists ---

#[test]
fn the_lines_of_an_item_begin_below_its_words() {
    let list = |text: &TextFormat| {
        for (at, _) in text.match_indices("- ") {
            text.hang(at..at + 2);
        }
    };
    let lefts = |view: Text, width: f32| {
        let mut window = Window::sized(view, width, 200.0);
        let commands = formatted(&mut window);
        let mut lines: Vec<(f32, f32)> = Vec::new();

        for glyph in glyph_runs(&commands).iter().flat_map(|run| &run.glyphs) {
            match lines.iter_mut().find(|(y, _)| *y == glyph.y) {
                Some((_, x)) => *x = x.min(glyph.x),
                None => lines.push((glyph.y, glyph.x)),
            }
        }

        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        lines.into_iter().map(|(_, x)| x).collect::<Vec<_>>()
    };
    // Two lines each: one for the item, and one for the words below it.
    let text = "- aaaa bbbb\ncccc dddd";
    let hung = lefts(Text::new(text).format(list), 60.0);

    assert_eq!(lefts(Text::new(text), 60.0), [0.0; 4]);
    assert_eq!(hung.len(), 4, "{hung:?}");
    assert!(hung[1] > 5.0, "{hung:?}");
    assert_eq!([hung[0], hung[2], hung[3]], [0.0; 3], "{hung:?}");
}

// --- Formats ---

/// Makes what is between stars bold, and puts a red square in the place of ":)".
fn message(text: &TextFormat) {
    let stars: Vec<usize> = text.match_indices('*').map(|(at, _)| at).collect();

    for pair in stars.chunks_exact(2) {
        text.style(pair[0]..=pair[1], |t| t.bold());
    }

    for (at, face) in text.match_indices(":)") {
        text.replace(
            at..at + face.len(),
            elg_ui::Rectangle.fill(RED).frame(14.0, 14.0),
        );
    }
}

/// The commands once what a format made is there.
fn formatted(window: &mut Window) -> Vec<Command> {
    window.step();

    window.tree.paint(window.root, 1.0).commands
}

#[test]
fn a_format_styles_parts_of_a_text_and_puts_views_in_the_place_of_others() {
    let mut window = Window::sized(Text::new("a *b* :) c").format(message), 400.0, 100.0);
    let commands = formatted(&mut window);
    let runs = glyph_runs(&commands);
    let counts: Vec<usize> = runs.iter().map(|run| run.glyphs.len()).collect();

    // "a" and "c" in the regular face, "*b*" in bold, and the square.
    assert_eq!(counts, [2, 3], "{runs:?}");
    assert_ne!(runs[0].font, runs[1].font);
    assert_eq!(reds(&commands).len(), 1);
}

#[test]
fn a_range_that_includes_its_end_has_all_of_the_character_that_is_there() {
    let shown = |format: fn(&TextFormat)| {
        let text = Text::new("a\u{ab}b\u{bb}cd").format(format);
        let mut window = Window::sized(text, 400.0, 100.0);

        formatted(&mut window);

        labels_of(&window)
    };
    let quoted = shown(|text| {
        let (from, to) = (text.find('\u{ab}').unwrap(), text.find('\u{bb}').unwrap());

        text.replace(from..=to, Text::new("1"));
    });
    let after = shown(|text| {
        let to = text.find('\u{bb}').unwrap();

        text.replace((Bound::Excluded(to), Bound::Unbounded), Text::new("2"));
    });

    assert_eq!(quoted, ["a1cd"]);
    assert_eq!(after, ["a\u{ab}b\u{bb}2"]);
}

#[test]
fn the_source_of_a_formatted_text_is_copied_and_what_it_shows_is_read() {
    let format = |text: &TextFormat| {
        for (at, name) in text.match_indices("<@7>") {
            text.replace(at..at + name.len(), Text::new("Ada"));
        }

        for (at, name) in text.match_indices("<@8>") {
            text.replace(
                at..at + name.len(),
                HStack::new()
                    .child(Text::new("Bob"))
                    .into_view()
                    .padding(2.0),
            );
        }
    };
    let source = "<@7> and <@8> met";
    let window = Window::sized(Text::new(source).format(format), 400.0, 100.0);

    assert_eq!(labels_of(&window), ["Ada and Bob met"]);
    assert_eq!(
        copied(Text::new(source).format(format)).as_deref(),
        Some(source)
    );
}

#[test]
fn styles_that_overlap_add_up_and_the_later_one_wins() {
    let format = |text: &TextFormat| {
        text.style(0..4, |t| t.bold().foreground_style(YELLOW));
        text.style(2..6, |t| t.foreground_style(RED));
    };
    let mut window = Window::sized(Text::new("aabbccdd").format(format), 400.0, 100.0);
    let commands = formatted(&mut window);
    let runs = glyph_runs(&commands);
    let looks: Vec<(usize, Option<Color>)> = runs
        .iter()
        .map(|run| (run.glyphs.len(), run.solid_color()))
        .collect();
    let bold = runs[0].font;

    assert_eq!(looks[0], (2, Some(YELLOW)));
    assert_eq!(looks[1], (2, Some(RED)));
    assert_eq!(runs[1].font, bold);
    assert_eq!(looks[2], (2, Some(RED)));
    assert_ne!(runs[2].font, bold);
    assert_eq!(looks[3].0, 2);
}

#[test]
fn a_format_runs_again_when_the_text_or_what_it_reads_changes_and_not_for_each_frame() {
    let runs: Rc<std::cell::Cell<u32>> = Rc::default();
    let (query, content) = (State::new("b".to_owned()), State::new("a b c".to_owned()));
    let counted = runs.clone();
    let text = Text::new(content).format(move |text| {
        counted.set(counted.get() + 1);

        for (at, found) in text.match_indices(&query.get()) {
            text.style(at..at + found.len(), |t| t.highlight(YELLOW));
        }
    });
    let mut window = Window::sized(text, 400.0, 100.0);
    let at = |window: &mut Window| -> Vec<f32> {
        rects(&formatted(window))
            .iter()
            .map(|rect| rect.rect.x)
            .collect()
    };
    let first = at(&mut window);

    at(&mut window);

    assert_eq!((first.len(), runs.get()), (1, 1));

    query.set("c".to_owned());

    let second = at(&mut window);

    assert!(second[0] > first[0], "{first:?} {second:?}");
    assert_eq!(runs.get(), 2);

    content.set("c c c".to_owned());

    assert_eq!((at(&mut window).len(), runs.get()), (3, 3));
}

#[test]
fn the_view_in_the_place_of_a_text_stays_the_same_one_while_the_text_around_it_changes() {
    let mounted: Rc<std::cell::Cell<u32>> = Rc::default();
    let content = State::new("a :) b".to_owned());
    let counted = mounted.clone();
    let text = Text::new(content).format(move |text| {
        for (at, face) in text.match_indices(":)") {
            let counted = counted.clone();

            text.replace(
                at..at + face.len(),
                elg_ui::Rectangle
                    .fill(RED)
                    .frame(14.0, 14.0)
                    .on_appear(move || counted.set(counted.get() + 1)),
            );
        }
    });
    let mut window = Window::sized(text, 400.0, 100.0);
    let before = reds(&formatted(&mut window));

    content.set("a longer :) b".to_owned());

    let after = reds(&formatted(&mut window));

    assert!(after[0].x > before[0].x + 20.0, "{before:?} {after:?}");
    assert_eq!(mounted.get(), 1);

    content.set("nothing".to_owned());

    assert!(reds(&formatted(&mut window)).is_empty());
}

#[test]
fn the_links_of_a_format_are_reached_in_the_order_of_the_text_when_one_comes_before_another() {
    let text = State::new("say [b] now".to_owned());
    let mut window = Window::sized(
        Text::new(text).format(|text| {
            for (name, link) in [("[a]", "first"), ("[b]", "second")] {
                if let Some(at) = text.find(name) {
                    text.replace(at..at + name.len(), Link::new(link, || {}));
                }
            }
        }),
        400.0,
        100.0,
    );

    window.frame();
    window.relayout();
    text.set("say [a] and [b] now".to_owned());
    window.frame();
    window.relayout();

    let focused = |window: &mut Window| {
        window.key(elg_ui::KeyKind::Down, elg_platform::Key::Tab);

        let tree = tree_of(window);
        let focused = tree.nodes.iter().find(|node| node.id == tree.focus);

        focused.map(|node| node.info.label.clone())
    };

    assert_eq!(focused(&mut window).as_deref(), Some("first"));
    assert_eq!(focused(&mut window).as_deref(), Some("second"));
}

#[test]
fn what_is_selected_stays_so_while_more_is_written_after_it() {
    let content = State::new(String::from("one two"));
    let mut window = Window::sized(
        Text::new(content)
            .format(|text| text.style(..3, |t| t.bold()))
            .selectable(true),
        400.0,
        100.0,
    );

    window.double_click(5.0, 10.0);

    let copied = |window: &mut Window| {
        window.press_with(
            elg_platform::Key::Letter('C'),
            elg_platform::primary_modifier(),
        );
        window.clipboard().text()
    };

    assert_eq!(copied(&mut window).as_deref(), Some("one"));

    content.set("one two three".into());
    flush_effects();
    window.step();
    window.clipboard().set_text("");
    assert_eq!(copied(&mut window).as_deref(), Some("one"));

    content.set("two".into());
    flush_effects();
    window.step();
    window.clipboard().set_text("");
    assert_eq!(copied(&mut window).as_deref(), Some(""));
}

#[test]
fn a_press_on_a_link_that_moves_on_selects_and_does_not_open_it() {
    let opened = Rc::new(Cell::new(0));
    let own = opened.clone();
    let text = Text::new("Read ")
        .child(Link::new("the whole guide", move || own.set(own.get() + 1)))
        .selectable(true);
    let mut window = Window::sized(text, 400.0, 100.0);

    window.step();

    // A hand that is not quite still presses it.
    window.down(60.0, 10.0);
    window.move_to(62.0, 11.0);
    window.up(62.0, 11.0);
    assert_eq!(opened.get(), 1);

    window.down(60.0, 10.0);
    window.move_to(100.0, 10.0);
    window.up(100.0, 10.0);
    window.press_with(
        elg_platform::Key::Letter('C'),
        elg_platform::primary_modifier(),
    );
    assert_eq!(opened.get(), 1);
    assert!(
        window
            .clipboard()
            .text()
            .is_some_and(|text| !text.is_empty() && "the whole guide".contains(&text))
    );
}

#[test]
fn the_pointer_is_a_hand_over_a_link_also_in_a_text_that_can_be_selected() {
    struct Boxed;

    impl LinkStyle for Boxed {
        fn make_body(&self, link: LinkConfiguration) -> View {
            link.label().padding(3.0)
        }
    }

    let over = |view: View| {
        let mut window = Window::sized(view, 400.0, 30.0);

        window.step();

        [5.0, 60.0].map(|x| {
            window.move_to(x, 10.0);
            window.events().pointer_style()
        })
    };
    let link = || Link::new("the whole guide", || {});
    let within = |link: Link| Text::new("Read ").child(link).selectable(true).into_view();
    let (hand, text) = (PointerStyle::Pointer, PointerStyle::Text);

    assert_eq!(over(link().into_view()), [hand, hand]);
    assert_eq!(over(within(link())), [text, hand]);
    assert_eq!(over(within(link().style(PlainLinkStyle))), [text, hand]);
    assert_eq!(over(within(link().style(Boxed))), [text, hand]);
    assert_eq!(
        over(within(link()).disabled(true)),
        [PointerStyle::Arrow; 2]
    );
}
