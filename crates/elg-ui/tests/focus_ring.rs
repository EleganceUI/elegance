//! The ring around the view that has focus: its shape, and what may cut it.

mod common;

use common::{Window, test_fonts};
use elg_geometry::{Alignment, FillRule, Path, Point, Rect};
use elg_paint::Color;
use elg_platform::Key;
use elg_render::display::{Command, RectCommand};
use elg_ui::{
    Button, DecorationExt, EffectsExt, EnvironmentExt, EventExt, FloatingContainerExt, FontsKey,
    IntoView, Rectangle, ScrollEvent, ScrollView, Shape, ShapeExt, TextField, Theme, ThemeKey,
    TokenSet, TokensExt, VStack, View, ViewExt, ZStack, window_layer,
};

const WIDTH: f32 = 2.0;
const GAP: f32 = 3.0;

/// A rectangle as it is drawn, and what cuts it: as far as it is seen.
#[derive(Debug, Clone)]
struct Drawn {
    rect: RectCommand,
    seen: Rect,
    /// Its place among all that is drawn.
    index: usize,
}

fn collect(
    commands: &[Command],
    moved: Point,
    seen: Rect,
    index: &mut usize,
    all: &mut Vec<Drawn>,
) {
    for command in commands {
        *index += 1;

        match command {
            Command::Rect(rect) => {
                let mut rect = rect.clone();

                rect.rect = rect.rect.translated(moved.x, moved.y);
                all.push(Drawn {
                    seen: rect.rect.intersection(seen),
                    rect,
                    index: *index,
                });
            }
            Command::Clip(clip) => {
                let cut = clip.rect.translated(moved.x, moved.y).intersection(seen);

                collect(&clip.children, moved, cut, index, all);
            }
            Command::Scroll(scroll) => {
                let cut = scroll
                    .viewport
                    .translated(moved.x, moved.y)
                    .intersection(seen);
                let moved = Point::new(moved.x - scroll.offset.x, moved.y - scroll.offset.y);

                collect(&scroll.children, moved, cut, index, all);
            }
            Command::Layer(layer) => collect(&layer.children, moved, seen, index, all),
            _ => {}
        }
    }
}

fn drawn(window: &Window) -> Vec<Drawn> {
    let list = window.tree.paint(window.root, 1.0);
    let mut all = Vec::new();

    collect(
        &list.commands,
        Point::default(),
        Rect::new(0.0, 0.0, 400.0, 300.0),
        &mut 0,
        &mut all,
    );

    all
}

/// The ring: the one rectangle that is an outline as thick as rings are, in their colour.
fn ring(window: &Window) -> Option<Drawn> {
    let rings: Vec<_> = drawn(window)
        .into_iter()
        .filter(|drawn| drawn.rect.border_width == WIDTH && drawn.rect.border.b > 0.9)
        .collect();

    assert!(rings.len() < 2, "{rings:?}");

    rings.into_iter().next()
}

fn step(window: &mut Window) {
    window.frame();
    window.relayout();
}

/// The view at the corner of a window of 400 by 300, with the keyboard on the first thing that takes it.
fn focused(view: impl IntoView) -> Window {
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

    window.press(Key::Tab);
    step(&mut window);

    window
}

/// Scrolls what is at (90, 90) down by `amount`.
fn scroll(window: &mut Window, amount: f32) {
    let mut event = ScrollEvent::new(Point::new(90.0, 90.0), 0.0, amount);

    event.precise = true;
    window.events.scroll(event);
    step(window);
}

fn shape(width: f32, height: f32, radius: f32) -> View {
    Rectangle
        .fill(Color::rgb(0.5, 0.5, 0.5))
        .frame(width, height)
        .clip_shape(Shape::rounded_rectangle(radius))
}

fn stop(width: f32, height: f32) -> View {
    shape(width, height, 0.0).focusable(true)
}

#[test]
fn the_ring_goes_around_the_corners_of_what_the_view_draws() {
    for (radius, outside) in [(0.0, 0.0), (4.0, 9.0), (20.0, 25.0)] {
        let window = focused(shape(80.0, 40.0, radius).focusable(true).padding(50.0));
        let ring = ring(&window).expect("a ring").rect;

        assert_eq!(ring.rect, Rect::new(45.0, 45.0, 90.0, 50.0));
        assert_eq!(ring.radii.top_left, outside, "around {radius}");
        assert_eq!(ring.radii.bottom_right, outside, "around {radius}");
    }

    // A view that draws no shape has a ring with the corners that the tokens say.
    let plain = Rectangle.fill(Color::WHITE).frame(20.0, 20.0).padding(10.0);
    let window = focused(plain.focusable(true).padding(50.0));

    assert_eq!(
        ring(&window).expect("a ring").rect.radii.top_left,
        8.0 + GAP + WIDTH
    );
}

#[test]
fn the_tokens_around_the_views_say_how_far_from_them_the_ring_is() {
    let set = TokenSet::new().length("classic.focus_ring.gap", 0.0);
    let view = shape(80.0, 40.0, 6.0).focusable(true).padding(50.0);
    let window = focused(view.tokens(set));
    let ring = ring(&window).expect("a ring").rect;

    // Its inside is the edge of the view.
    assert_eq!(ring.rect, Rect::new(48.0, 48.0, 84.0, 44.0));
    assert_eq!(ring.radii.top_left, 6.0 + WIDTH);
}

#[test]
fn a_view_that_cuts_what_is_in_it_leaves_the_ring_whole() {
    let whole = Rect::new(45.0, 45.0, 90.0, 50.0);
    let card = || stop(80.0, 40.0).clip_shape(Shape::rounded_rectangle(10.0));
    let views = [
        card().padding(50.0),
        // Through several, of which some change nothing about how it looks.
        card()
            .content_shape(Rectangle)
            .shadow(elg_paint::Shadow::default())
            .clip_shape(Rectangle)
            .padding(50.0),
        ScrollView::new(stop(80.0, 40.0))
            .frame(80.0, 40.0)
            .padding(50.0),
        card()
            .offset(20.0, 10.0)
            .padding_insets(elg_geometry::EdgeInsets {
                top: 40.0,
                leading: 30.0,
                bottom: 0.0,
                trailing: 0.0,
            }),
    ];

    for (index, view) in views.into_iter().enumerate() {
        let window = focused(view);
        let ring = ring(&window).expect("a ring");

        assert_eq!(ring.rect.rect, whole, "{index}");
        assert_eq!(ring.seen, whole, "{index}");
    }
}

#[test]
fn the_ring_of_a_view_that_is_partly_scrolled_away_ends_where_the_view_does() {
    let rows = VStack::new()
        .spacing(0.0)
        .child(stop(80.0, 40.0))
        .child(Rectangle.fill(Color::WHITE).frame(80.0, 400.0));
    let mut window = focused(ScrollView::new(rows).frame(80.0, 100.0).padding(50.0));

    scroll(&mut window, 15.0);

    let half = ring(&window).expect("a ring");

    assert_eq!(half.rect.rect, Rect::new(45.0, 30.0, 90.0, 50.0));
    // Not over what is above the scroll view, but for as much as a ring has around its view.
    assert_eq!(half.seen, Rect::new(45.0, 45.0, 90.0, 35.0));

    scroll(&mut window, 100.0);

    assert!(ring(&window).is_none(), "nothing of the view is seen");
}

#[test]
fn what_lies_over_the_view_lies_over_its_ring() {
    let cover = Color::rgb(0.0, 1.0, 0.0);
    let over = |view: View| {
        view.overlay_aligned(
            Rectangle.fill(cover).frame(30.0, 30.0),
            Alignment::TOP_LEADING,
        )
        .padding(50.0)
    };
    let index_of_cover = |window: &Window| {
        let all = drawn(window);
        let found = all.iter().find(|drawn| {
            matches!(&drawn.rect.fill, elg_paint::ShapeStyle::Color(color) if *color == cover)
        });

        found.expect("what covers it").index
    };
    let card = || stop(80.0, 40.0).clip_shape(Shape::rounded_rectangle(10.0));
    let window = focused(over(card()));

    assert!(ring(&window).expect("a ring").index < index_of_cover(&window));

    // One beside it does not, whichever is drawn first.
    let window = focused(
        VStack::new()
            .spacing(0.0)
            .child(card())
            .child(Rectangle.fill(cover).frame(80.0, 40.0))
            .padding(50.0),
    );

    assert!(ring(&window).expect("a ring").index > index_of_cover(&window));
}

/// The place of the first rectangle of this colour among all that is drawn.
fn index_of(window: &Window, color: Color) -> usize {
    let all = drawn(window);
    let found = all.iter().find(
        |drawn| matches!(&drawn.rect.fill, elg_paint::ShapeStyle::Color(fill) if *fill == color),
    );

    found.expect("a rectangle of the color").index
}

#[test]
fn a_view_that_is_in_front_as_a_whole_is_in_front_of_the_ring() {
    let (cover, inside) = (Color::rgb(0.0, 1.0, 0.0), Color::rgb(0.0, 0.5, 0.0));
    let filled = |color: Color, side: f32| Rectangle.fill(color).frame(side, side);
    // Each has something of its own that covers the view, on or below which it draws more.
    let covers = [
        ZStack::new()
            .child(filled(cover, 60.0))
            .child(filled(inside, 40.0))
            .into_view(),
        VStack::new()
            .child(filled(cover, 40.0))
            .child(filled(inside, 40.0))
            .into_view(),
        filled(inside, 40.0).background(cover),
        filled(cover, 40.0).overlay(filled(inside, 20.0)),
        filled(cover, 60.0)
            .overlay(filled(inside, 20.0))
            .floating_container(),
    ];

    for (index, front) in covers.into_iter().enumerate() {
        let window = focused(
            ZStack::new()
                .child(stop(80.0, 40.0))
                .child(front)
                .padding(50.0),
        );
        let ring = ring(&window).expect("a ring").index;

        assert!(ring < index_of(&window, cover), "{index}");
        assert!(ring < index_of(&window, inside), "{index}");
    }
}

#[test]
fn what_is_drawn_first_in_a_view_does_not_hold_its_ring_back() {
    let below = Color::rgb(0.0, 1.0, 0.0);
    let window = focused(
        stop(80.0, 40.0)
            .background(below)
            .overlay(Rectangle.fill(Color::CLEAR))
            .padding(50.0),
    );

    assert!(ring(&window).expect("a ring").index > index_of(&window, below));
}

#[test]
fn nothing_is_left_of_the_ring_where_nothing_is_left_of_the_view() {
    // One leaves the upper half to be seen, and the one around it only what is below that.
    let half = |view: View, moved: f32| {
        view.offset(0.0, moved)
            .frame(80.0, 20.0)
            .clip_shape(Rectangle)
    };
    let upper = || half(stop(80.0, 40.0), 10.0);
    let both = half(
        VStack::new()
            .spacing(0.0)
            .child(upper())
            .child(Rectangle.fill(Color::WHITE).frame(80.0, 20.0))
            .into_view(),
        -10.0,
    );

    assert!(ring(&focused(upper().padding(50.0))).is_some());
    assert!(ring(&focused(both.padding(50.0))).is_none());
}

#[test]
fn the_ring_ends_where_the_shape_does_that_cuts_the_view() {
    // Nothing is inside of a path that has nothing in it.
    let nothing = Shape::custom(|_| Path::new(), FillRule::NonZero);

    assert!(ring(&focused(stop(80.0, 40.0).clip_shape(nothing).padding(50.0))).is_none());

    // The circle is as wide as the view is high, in the middle of it.
    let round = focused(stop(80.0, 40.0).clip_shape(Shape::circle()).padding(50.0));

    assert_eq!(
        ring(&round).expect("a ring").seen,
        Rect::new(65.0, 45.0, 50.0, 50.0)
    );

    let path = Shape::custom(
        |_| {
            let mut path = Path::new();

            path.move_to(Point::new(10.0, 10.0))
                .line_to(Point::new(30.0, 10.0))
                .line_to(Point::new(30.0, 30.0))
                .line_to(Point::new(10.0, 30.0))
                .close();

            path
        },
        FillRule::NonZero,
    );
    let drawn = focused(stop(80.0, 40.0).clip_shape(path).padding(50.0));

    assert_eq!(
        ring(&drawn).expect("a ring").seen,
        Rect::new(55.0, 55.0, 30.0, 30.0)
    );
}

#[test]
fn a_ring_inside_of_its_view_is_not_cut() {
    let set = TokenSet::new().length("classic.focus_ring.gap", -6.0);
    let view = stop(80.0, 40.0).clip_shape(Rectangle).padding(50.0);
    let ring = ring(&focused(view.tokens(set))).expect("a ring");

    assert_eq!(ring.rect.rect, Rect::new(54.0, 54.0, 72.0, 32.0));
    assert_eq!(ring.seen, ring.rect.rect);
}

#[test]
fn a_view_that_is_faded_fades_its_ring() {
    let view = stop(80.0, 40.0)
        .clip_shape(Shape::rounded_rectangle(10.0))
        .opacity(0.5)
        .padding(50.0);
    let window = focused(view);
    let list = window.tree.paint(window.root, 1.0);
    let in_layer = list.commands.iter().any(|command| {
        matches!(command, Command::Layer(layer) if layer.opacity == 0.5
        && layer.children.iter().any(|child| {
            matches!(child, Command::Rect(rect) if rect.border_width == WIDTH)
        }))
    });

    assert!(in_layer, "{:?}", list.commands);
}

#[test]
fn a_text_field_at_the_edge_of_what_cuts_it_has_its_whole_ring() {
    let text = elg_reactive::State::new(String::new());
    let field = TextField::new("Name", text)
        .frame(100.0, 32.0)
        .clip_shape(Rectangle)
        .padding(50.0);
    let window = focused(field);
    let ring = ring(&window).expect("a ring");

    // Across: down it is as high as its text, and not as what cuts it.
    assert_eq!((ring.rect.rect.x, ring.rect.rect.width), (48.0, 104.0));
    assert_eq!((ring.seen.x, ring.seen.width), (48.0, 104.0));
}

#[test]
fn a_button_in_a_card_that_fits_it_has_its_whole_ring() {
    let window = focused(
        Button::new("Save", || {})
            .clip_shape(Shape::rounded_rectangle(8.0))
            .padding(50.0),
    );
    let ring = ring(&window).expect("a ring");

    assert_eq!(ring.rect.rect.x, 45.0);
    assert_eq!(ring.seen, ring.rect.rect);
}
