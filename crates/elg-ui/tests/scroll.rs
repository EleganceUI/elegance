//! The scroll view: its layout, what the wheel, the keys, the bars and focus do to the offset, and
//! how what is under the pointer follows it.

mod common;

use common::{Stops, Window, square};
use elg_animation::{Animation, set_frame_time, with_animation};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle, UnitPoint};
use elg_platform::Key;
use elg_reactive::{Scope, State, batch, effect};
use elg_render::display::{Command, RectCommand, Scroll};
use elg_ui::{
    AnimationExt, EnvironmentExt, EventExt, ForEach, If, IntoView, KeyKind, LayoutExt,
    ReducedMotionKey, ScrollAlignment, ScrollAxes, ScrollEvent, ScrollFit, ScrollIndicators,
    ScrollPosition, ScrollToOptions, ScrollView, Shape, Spacer, StyleExt, VStack, View,
};
use std::cell::Cell;
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// A scroll view of 20 by 100 over a column 400 tall, from the corner of the window.
fn tall() -> Window {
    Window::sized(ScrollView::new(square().frame(20.0, 400.0)), 20.0, 100.0)
}

fn wheel(window: &mut Window, dx: f32, dy: f32, precise: bool) -> bool {
    let mut event = ScrollEvent::new(Point::new(5.0, 5.0), dx, dy);

    event.precise = precise;
    window.events.scroll(event);

    window.events.consumed()
}

fn scrolls(window: &Window, scale: f32) -> Vec<Scroll> {
    window
        .tree
        .paint(window.root, scale)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Scroll(scroll) => Some(scroll),
            _ => None,
        })
        .collect()
}

/// How far the first scroll view in the window is scrolled, as it is drawn.
fn offset(window: &Window) -> Point {
    scrolls(window, 1.0)[0].offset
}

fn rects(window: &Window) -> Vec<RectCommand> {
    fn among(commands: Vec<Command>) -> Vec<RectCommand> {
        commands
            .into_iter()
            .flat_map(|command| match command {
                Command::Rect(rect) => vec![rect],
                Command::Clip(clip) => among(clip.children),
                _ => Vec::new(),
            })
            .collect()
    }

    among(window.tree.paint(window.root, 1.0).commands)
}

/// The thumbs of the scroll bars, which are drawn after the scroll command.
fn bars(window: &Window) -> Vec<Rect> {
    rects(window)
        .into_iter()
        .filter(|rect| {
            near(rect.radii.top_left, 3.0) && matches!(rect.fill, ShapeStyle::Color(c) if c.a < 0.6)
        })
        .map(|rect| rect.rect)
        .collect()
}

fn key(window: &mut Window, key: Key) -> bool {
    window.key(KeyKind::Down, key)
}

/// Lets time pass for what is gliding.
fn after(seconds: f64) {
    set_frame_time(seconds);
}

#[test]
fn a_scroll_view_takes_all_it_is_offered_and_its_contents_size_where_nothing_is() {
    let window = tall();

    assert_eq!(
        window.tree.frame(window.root).unwrap().size(),
        Size::new(20.0, 100.0)
    );

    let ideal = window
        .tree
        .size_that_fits(window.root, ProposedSize::default());

    assert_eq!(ideal, Size::new(20.0, 400.0));

    let across = window.tree.size_that_fits(
        window.root,
        ProposedSize {
            width: Some(50.0),
            height: None,
        },
    );

    assert_eq!(across, Size::new(50.0, 400.0));
}

#[test]
fn the_content_starts_at_the_corner_along_the_axes_that_scroll_and_is_centred_across_them() {
    let window = Window::sized(ScrollView::new(square().frame(160.0, 288.0)), 180.0, 100.0);
    let scroll = &scrolls(&window, 1.0)[0];
    let Command::Rect(content) = &scroll.children[0] else {
        panic!("{scroll:?}");
    };

    assert!(near(content.rect.x, 10.0) && near(content.rect.y, 0.0));

    let both = Window::sized(
        ScrollView::new(square().frame(400.0, 288.0)).axes(ScrollAxes::Both),
        180.0,
        100.0,
    );
    let scroll = &scrolls(&both, 1.0)[0];
    let Command::Rect(content) = &scroll.children[0] else {
        panic!("{scroll:?}");
    };

    assert!(near(content.rect.x, 0.0) && near(content.rect.width, 400.0));
}

/// A square of 30 points, one of 60 while there is `more`, a spacer, and one of 10 at the end.
fn spaced(more: State<bool>) -> VStack {
    VStack::new()
        .spacing(0.0)
        .child(square().frame(20.0, 30.0))
        .child(If::new(more, square().frame(20.0, 60.0)))
        .child(Spacer::new().min_length(0.0))
        .child(square().frame(20.0, 10.0))
}

/// Where the last square in the first scroll view is, in the content.
fn last_square(window: &Window) -> f32 {
    scrolls(window, 1.0)[0]
        .children
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect.y),
            _ => None,
        })
        .next_back()
        .expect("a square")
}

#[test]
fn a_spacer_has_the_room_that_is_left_to_fill_only_where_the_view_is_told_to_fill() {
    let more = State::new(false);
    let ideal = Window::sized(ScrollView::new(spaced(more)), 20.0, 100.0);

    assert_eq!(last_square(&ideal), 30.0, "right after what is before it");

    let mut window = Window::sized(
        ScrollView::new(spaced(more)).fit(ScrollFit::Fill),
        20.0,
        100.0,
    );

    assert_eq!(last_square(&window), 90.0, "at the end of the view");
    assert!(!wheel(&mut window, 0.0, 50.0, true), "it all shows");

    window.resize(20.0, 95.0);
    window.relayout();
    assert_eq!(last_square(&window), 85.0, "it goes with the view");

    // What is longer than the view scrolls, with nothing left for the spacer.
    more.set(true);
    window.frame();
    window.resize(20.0, 80.0);
    window.relayout();
    assert_eq!(last_square(&window), 90.0);
    assert!(wheel(&mut window, 0.0, 1000.0, true));
    assert_eq!(offset(&window).y, 20.0);
}

#[test]
fn a_view_that_hugs_its_content_is_as_long_as_that_until_it_runs_out_of_room() {
    let more = State::new(false);
    let mut window = Window::sized(
        ScrollView::new(spaced(more)).fit(ScrollFit::Hug),
        20.0,
        80.0,
    );
    let length = |window: &Window| {
        let offered = ProposedSize {
            width: Some(20.0),
            height: Some(80.0),
        };

        window.tree.size_that_fits(window.root, offered).height
    };

    // A spacer takes all that is offered.
    assert_eq!(length(&window), 80.0);

    let short = Window::sized(
        ScrollView::new(square().frame(20.0, 40.0)).fit(ScrollFit::Hug),
        20.0,
        80.0,
    );

    assert_eq!(length(&short), 40.0);

    more.set(true);
    window.frame();
    window.relayout();
    assert_eq!(length(&window), 80.0);
    assert!(wheel(&mut window, 0.0, 1000.0, true));
    assert_eq!(offset(&window).y, 20.0);
}

#[test]
fn a_wheel_scrolls_by_what_it_says_and_a_notch_glides_where_a_fine_scroll_does_not() {
    let mut window = tall();

    after(10.0);
    assert!(wheel(&mut window, 0.0, 30.0, true));
    assert_eq!(offset(&window), Point::new(0.0, 30.0));

    // A notch glides over 0.16 seconds.
    after(20.0);
    assert!(wheel(&mut window, 0.0, 48.0, false));
    assert_eq!(offset(&window), Point::new(0.0, 30.0));

    after(20.08);
    let half = offset(&window).y;

    assert!(half > 30.0 && half < 78.0, "{half}");

    after(20.2);
    assert_eq!(offset(&window), Point::new(0.0, 78.0));
    after(0.0);
}

#[test]
fn the_offset_is_held_in_range_and_a_wheel_that_cannot_move_it_goes_to_the_view_around() {
    let mut window = tall();

    assert!(wheel(&mut window, 0.0, 1000.0, true));
    assert_eq!(offset(&window), Point::new(0.0, 300.0));

    // At the end it is not taken.
    assert!(!wheel(&mut window, 0.0, 5.0, true));

    assert!(wheel(&mut window, 0.0, -1000.0, true));
    assert_eq!(offset(&window), Point::new(0.0, 0.0));
    assert!(!wheel(&mut window, 0.0, -5.0, true));

    // A view that does not scroll that way does not take that way.
    assert!(!wheel(&mut window, 20.0, 0.0, true));
}

#[test]
fn an_inner_scroll_view_that_cannot_move_lets_the_outer_one_scroll() {
    // The inner view has all its content in sight, so what it is given is the outer view's.
    let inner = ScrollView::new(square().frame(20.0, 100.0)).frame(20.0, 100.0);
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(inner)
                .child(square().frame(20.0, 300.0)),
        ),
        20.0,
        200.0,
    );

    assert!(wheel(&mut window, 0.0, 30.0, true));
    assert_eq!(offset(&window), Point::new(0.0, 30.0));
}

#[test]
fn a_view_that_scrolls_sideways_only_takes_the_notches_of_a_wheel() {
    let mut window = Window::sized(
        ScrollView::new(square().frame(300.0, 20.0)).axes(ScrollAxes::Horizontal),
        100.0,
        20.0,
    );

    // A notch of a wheel is sideways; a fine scroll of a touch pad is not turned.
    assert!(wheel(&mut window, 0.0, 30.0, false));
    after(10.0);
    assert_eq!(offset(&window), Point::new(30.0, 0.0));
    assert!(!wheel(&mut window, 0.0, 30.0, true));
    set_frame_time(0.0);
}

#[test]
fn the_offset_the_renderer_is_given_is_on_whole_pixels_of_the_window() {
    let mut window = tall();

    assert!(wheel(&mut window, 0.0, 10.3, true));

    for (scale, expected) in [(1.0_f32, 10.0_f32), (2.0, 10.5), (1.5, 10.0), (1.25, 10.4)] {
        let offset = scrolls(&window, scale)[0].offset.y;

        assert!(near(offset, expected), "{scale}: {offset}");
    }
}

#[test]
fn what_is_under_the_pointer_is_what_is_drawn_there_after_scrolling() {
    let clicks = Rc::new(Cell::new(Vec::new()));
    let log = clicks.clone();
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(square().frame(60.0, 100.0))
                .child(square().frame(60.0, 100.0).on_click(move |_| {
                    let mut seen = log.take();

                    seen.push(2);
                    log.set(seen);
                }))
                .child(square().frame(60.0, 100.0)),
        ),
        60.0,
        100.0,
    );

    window.click(10.0, 50.0);
    assert!(clicks.take().is_empty());

    assert!(wheel(&mut window, 0.0, 100.0, true));
    window.click(10.0, 50.0);

    assert_eq!(clicks.take(), vec![2]);
}

#[test]
fn the_keys_a_view_inside_does_not_take_scroll_by_a_line_a_page_or_to_an_end() {
    let stops = Stops::new();
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(stops.stop("a"))
                .child(square().frame(20.0, 400.0)),
        ),
        50.0,
        100.0,
    );

    window.press(Key::Tab);

    let top = |window: &Window| offset(window).y;

    assert!(key(&mut window, Key::Down));
    after(10.0);
    assert_eq!(top(&window), 40.0);

    assert!(key(&mut window, Key::PageDown));
    after(20.0);
    assert_eq!(top(&window), 130.0);

    assert!(key(&mut window, Key::Up));
    after(30.0);
    assert_eq!(top(&window), 90.0);

    assert!(key(&mut window, Key::End));
    after(40.0);
    let end = top(&window);

    assert!(end > 300.0);
    assert!(
        !key(&mut window, Key::End),
        "nothing more to do: the key goes on"
    );

    assert!(key(&mut window, Key::Home));
    after(50.0);
    assert_eq!(top(&window), 0.0);

    // Keys that are not for it are not taken.
    assert!(!key(&mut window, Key::Letter('Q')));
    assert!(!key(&mut window, Key::Space));
    set_frame_time(0.0);
}

#[test]
fn tab_to_a_view_that_is_out_of_sight_scrolls_to_it() {
    let stops = Stops::new();
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(stops.stop("a"))
                .child(square().frame(20.0, 300.0))
                .child(stops.stop("b")),
        ),
        50.0,
        100.0,
    );

    set_frame_time(0.0);
    window.press(Key::Tab);
    assert_eq!(offset(&window).y, 0.0);

    window.press(Key::Tab);
    set_frame_time(10.0);

    // The second view is at the bottom of the content: it is in sight now.
    assert!(offset(&window).y > 200.0, "{:?}", offset(&window));

    window.press(Key::Tab);
    set_frame_time(20.0);
    assert!(offset(&window).y < 5.0, "back to the first");
    set_frame_time(0.0);
}

#[test]
fn a_view_brings_what_takes_the_focus_to_where_it_is_told() {
    let shown = |options: fn(ScrollToOptions) -> ScrollToOptions| {
        let stops = Stops::new();
        let mut window = Window::sized(
            ScrollView::new(
                VStack::new()
                    .spacing(0.0)
                    .child(square().frame(20.0, 50.0))
                    .child(stops.stop("a"))
                    .child(square().frame(20.0, 80.0))
                    .child(stops.stop("b"))
                    .child(square().frame(20.0, 300.0)),
            )
            .reveal(options),
            50.0,
            100.0,
        );

        set_frame_time(0.0);

        [10.0, 20.0].map(|time| {
            window.press(Key::Tab);
            set_frame_time(time);

            offset(&window).y
        })
    };

    // The first is at 50, and the second at 150. Both are 20 high.
    assert_eq!(shown(|to| to), [0.0, 78.0]);
    assert_eq!(shown(|to| to.margin(35)), [5.0, 105.0]);
    assert_eq!(shown(|to| to.align(ScrollAlignment::Center)), [10.0, 110.0]);
    assert_eq!(
        shown(|to| to.align(ScrollAlignment::Center).if_hidden(true)),
        [0.0, 110.0]
    );
    // A margin that the view has no room for does not push it out again.
    assert_eq!(shown(|to| to.margin(500)), [0.0, 100.0]);
    set_frame_time(0.0);
}

fn long_view() -> Window {
    // The content of the golden dump: 160 by 288 in a view of 180 by 100.
    Window::sized(
        ScrollView::new(square().frame(160.0, 288.0)).frame(180.0, 100.0),
        200.0,
        60.0,
    )
}

#[test]
fn the_bars_are_hidden_until_the_pointer_is_over_and_then_the_thumb_is_the_one_of_the_golden_dump()
{
    let mut window = long_view();

    set_frame_time(0.0);
    assert!(bars(&window).is_empty());

    window.move_to(90.0, 50.0);
    window.frame();
    set_frame_time(1.0);

    let shown = bars(&window);

    assert_eq!(shown.len(), 1);
    assert!(near(shown[0].x, 172.0) && near(shown[0].y, 2.0));
    assert!(near(shown[0].width, 6.0) && near(shown[0].height, 33.333));

    // Fading out when the pointer leaves, after a pause.
    window.events.pointer_left();
    window.frame();
    set_frame_time(1.5);
    assert!(!bars(&window).is_empty());
    set_frame_time(5.0);
    assert!(bars(&window).is_empty());
    set_frame_time(0.0);
}

/// The bars of a view that scrolls both ways, as `make` puts it into something of 180 by 100.
fn bars_in(make: impl Fn(View) -> View) -> Vec<Rect> {
    let view = ScrollView::new(square().frame(400.0, 288.0)).axes(ScrollAxes::Both);
    let mut window = Window::sized(make(view.into_view()).frame(180.0, 100.0), 200.0, 60.0);

    window.move_to(90.0, 50.0);
    window.frame();
    set_frame_time(1.0);

    let shown = bars(&window);

    set_frame_time(0.0);

    shown
}

#[test]
fn a_bar_stays_out_of_the_round_corners_of_what_it_is_in() {
    let plain = bars_in(|view| view);
    let in_card = |corner: f32| {
        move |view: View| view.background_in(Color::BLACK, Shape::rounded_rectangle(corner))
    };
    let of = |shown: &[Rect]| (shown[0].y, shown[1].x);

    assert_eq!(of(&plain), (2.0, 2.0));
    // It begins where the edge is straight, as its own end is round as well.
    assert_eq!(of(&bars_in(in_card(20.0))), (17.0, 17.0));
    assert_eq!(of(&bars_in(|view| view.corner_radius(20.0))), (17.0, 17.0));
    assert_eq!(
        of(&bars_in(
            |view| view.clip_shape(Shape::rounded_rectangle(20.0))
        )),
        (17.0, 17.0)
    );
    // Small corners leave it where it is, and square ones.
    assert_eq!(bars_in(in_card(4.0)), plain);
    assert_eq!(bars_in(in_card(0.0)), plain);

    // As far from the curve as from the edge, wherever that is.
    let inset = 2.0;
    let shown = bars_in(|view| {
        view.padding(inset)
            .background_in(Color::BLACK, Shape::rounded_rectangle(20.0))
    });
    let (middle, own) = (shown[0].max_x() - 3.0, shown[0].y + 3.0);
    let apart = (middle - 160.0).hypot(own - 20.0);

    assert!(near(apart, 20.0 - 5.0), "{shown:?}");
    // Far from the corners there is nothing to stay out of.
    let shown = bars_in(|view| {
        view.padding(20.0)
            .background_in(Color::BLACK, Shape::rounded_rectangle(20.0))
    });

    assert_eq!(of(&shown), (22.0, 22.0));
}

#[test]
fn both_axes_have_a_bar_and_the_corner_is_left_free() {
    let mut window = Window::sized(
        ScrollView::new(square().frame(400.0, 288.0))
            .axes(ScrollAxes::Both)
            .frame(180.0, 100.0),
        200.0,
        60.0,
    );

    window.move_to(90.0, 50.0);
    window.frame();
    set_frame_time(1.0);

    let shown = bars(&window);

    assert_eq!(shown.len(), 2);
    assert!(near(shown[0].height, 33.333));
    assert!(near(shown[1].x, 2.0) && near(shown[1].y, 92.0));
    assert!(near(shown[1].width, 75.6) && near(shown[1].height, 6.0));
    set_frame_time(0.0);
}

#[test]
fn a_view_that_fits_has_no_bar_and_bars_can_be_left_out() {
    let mut window = Window::sized(
        ScrollView::new(square().frame(160.0, 50.0)).frame(180.0, 100.0),
        200.0,
        60.0,
    );

    window.move_to(90.0, 50.0);
    window.frame();
    set_frame_time(1.0);
    assert!(bars(&window).is_empty());

    let mut none = Window::sized(
        ScrollView::new(square().frame(160.0, 288.0))
            .indicators(ScrollIndicators::Never)
            .frame(180.0, 100.0),
        200.0,
        60.0,
    );

    none.move_to(90.0, 50.0);
    none.frame();
    assert!(bars(&none).is_empty());

    // They can show without the pointer, and take a press then.
    let mut always = Window::sized(
        ScrollView::new(square().frame(160.0, 200.0)).indicators(ScrollIndicators::Always),
        180.0,
        100.0,
    );
    let bar = bars(&always)[0];

    set_frame_time(5.0);
    assert_eq!(bars(&always).len(), 1);

    // They do not fade either, for which there would be frames to draw.
    always.move_to(90.0, 50.0);
    always.move_to(400.0, 50.0);
    assert!(!always.tree.paint(always.root, 1.0).animating);

    let (x, y) = (bar.x + 3.0, bar.y + 10.0);

    always.down(x, y);
    always.move_to(x, y + 10.0);
    always.up(x, y + 10.0);
    always.relayout();
    assert!(offset(&always).y > 15.0, "{:?}", offset(&always));
    set_frame_time(0.0);
}

#[test]
fn dragging_a_thumb_scrolls_by_its_travel_and_the_press_is_the_bars_and_not_the_contents() {
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let mut window = Window::sized(
        ScrollView::new(
            square()
                .frame(180.0, 288.0)
                .on_click(move |_| counted.set(counted.get() + 1)),
        )
        .frame(180.0, 100.0),
        200.0,
        60.0,
    );

    set_frame_time(0.0);
    window.move_to(90.0, 50.0);
    window.frame();
    set_frame_time(1.0);

    // The thumb is 33.3 long on a track of 96: the travel is 62.7 for the range of 188.
    window.move_to(175.0, 10.0);
    window.down(175.0, 10.0);
    window.move_to(175.0, 10.0 + 31.35);
    window.up(175.0, 10.0 + 31.35);

    let moved = offset(&window).y;

    assert!(near(moved, 94.0), "{moved}");
    assert_eq!(clicks.get(), 0, "the press was the bar's");

    // Where there is no bar, the content has it.
    window.click(50.0, 50.0);
    assert_eq!(clicks.get(), 1);
    set_frame_time(0.0);
}

#[test]
fn a_scroll_position_scrolls_it_from_code_also_before_it_is_built() {
    let position = ScrollPosition::new();

    position.scroll_to_end();

    let window = Window::sized(
        ScrollView::new(square().frame(20.0, 400.0)).position(position.clone()),
        20.0,
        100.0,
    );

    assert_eq!(offset(&window).y, 300.0);

    position.scroll_to_top();
    window.relayout();
    assert_eq!(offset(&window).y, 0.0);

    with_animation(Animation::smooth(0.45), || position.scroll_to_end());
    window.relayout();
    assert_eq!(offset(&window).y, 0.0, "it glides");
    set_frame_time(100.0);
    assert_eq!(offset(&window).y, 300.0);
    set_frame_time(0.0);
}

#[test]
fn a_position_that_outlives_its_scroll_view_does_nothing() {
    let position = ScrollPosition::new();

    {
        let window = Window::sized(
            ScrollView::new(square().frame(20.0, 400.0)).position(position.clone()),
            20.0,
            100.0,
        );

        position.scroll_to_end();
        window.relayout();
    }

    position.scroll_to_end();
    with_animation(Animation::smooth(0.45), || position.scroll_to_top());
}

#[test]
fn a_view_that_sticks_to_the_end_stays_there_as_the_content_grows_and_stays_put_when_scrolled_back()
{
    let more = State::new(false);
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(square().frame(20.0, 100.0))
                .child(square().frame(20.0, 100.0))
                .child(If::new(more, square().frame(20.0, 100.0))),
        )
        .anchor(UnitPoint::BOTTOM),
        20.0,
        100.0,
    );

    // It starts at the end.
    assert_eq!(offset(&window).y, 100.0);

    more.set(true);
    window.frame();
    window.relayout();
    assert_eq!(offset(&window).y, 200.0, "it went with the end");

    // Scrolled back, it stays where it is as the content grows.
    assert!(wheel(&mut window, 0.0, -1000.0, true));
    more.set(false);
    window.frame();
    window.relayout();
    more.set(true);
    window.frame();
    window.relayout();
    assert_eq!(offset(&window).y, 0.0);
}

#[test]
fn a_view_that_sticks_to_the_end_glides_there_as_the_content_grows_in_an_animation() {
    let more = State::new(false);
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(square().frame(20.0, 200.0))
                .child(If::new(more, square().frame(20.0, 100.0))),
        )
        .anchor(UnitPoint::BOTTOM),
        20.0,
        100.0,
    );

    window.set_time(0.0);
    assert_eq!(offset(&window).y, 100.0);

    with_animation(Animation::linear(1.0), || more.set(true));

    for (time, reached) in [(0.0, 100.0), (0.5, 150.0), (1.0, 200.0)] {
        window.set_time(time);
        assert_eq!(offset(&window).y, reached, "at {time}");
    }
}

#[test]
fn a_view_starts_at_its_anchor_and_goes_with_it_along_both_axes() {
    let more = State::new(false);
    let mut window = Window::sized(
        ScrollView::new(
            elg_ui::HStack::new()
                .spacing(0.0)
                .child(square().frame(400.0, 300.0))
                .child(If::new(more, square().frame(200.0, 500.0))),
        )
        .axes(ScrollAxes::Both)
        .anchor(UnitPoint::CENTER),
        100.0,
        100.0,
    );

    assert_eq!(offset(&window), Point::new(150.0, 100.0));

    more.set(true);
    window.frame();
    window.relayout();
    assert_eq!(offset(&window), Point::new(250.0, 200.0));

    // Scrolled off it along one axis, it goes with it along the other.
    assert!(wheel(&mut window, 40.0, 0.0, true));
    more.set(false);
    window.frame();
    window.relayout();
    assert_eq!(offset(&window), Point::new(290.0, 100.0));

    // A view that is larger than its content is at the start of it.
    let small = Window::sized(
        ScrollView::new(square().frame(40.0, 40.0)).anchor(UnitPoint::BOTTOM),
        100.0,
        100.0,
    );

    assert_eq!(offset(&small), Point::default());
}

#[test]
fn a_view_whose_anchor_changes_goes_with_the_new_one_from_where_that_is() {
    let (more, anchor) = (State::new(false), State::new(UnitPoint::TOP));
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(square().frame(20.0, 300.0))
                .child(If::new(more, square().frame(20.0, 100.0))),
        )
        .anchor(anchor),
        20.0,
        100.0,
    );
    let mut change = |change: &dyn Fn()| {
        change();
        window.frame();
        window.relayout();

        offset(&window).y
    };

    // It is not at the end, so it does not go there.
    assert_eq!(change(&|| anchor.set(UnitPoint::BOTTOM)), 0.0);
    assert_eq!(change(&|| more.set(true)), 0.0);
}

#[test]
fn a_view_that_scrolls_sideways_is_scrolled_to_both_ends() {
    let position = ScrollPosition::new();
    let window = Window::sized(
        ScrollView::new(square().frame(400.0, 20.0))
            .axes(ScrollAxes::Horizontal)
            .anchor(UnitPoint::TRAILING)
            .position(position.clone()),
        100.0,
        20.0,
    );

    assert_eq!(offset(&window).x, 300.0);
    position.scroll_to_top();
    window.relayout();
    assert_eq!(offset(&window).x, 0.0);
    position.scroll_to_end();
    window.relayout();
    assert_eq!(offset(&window).x, 300.0);
}

#[test]
fn a_view_at_its_anchor_goes_with_it_as_reduced_motion_and_the_animation_around_it_say() {
    let half_way = |reduced: bool, implicit: bool| {
        let more = State::new(false);
        let view = ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(square().frame(20.0, 200.0))
                .child(If::new(more, square().frame(20.0, 100.0))),
        )
        .anchor(UnitPoint::BOTTOM);
        let view = if implicit {
            view.animation(Animation::linear(1.0), more)
        } else {
            view.into_view()
        };
        let mut window = Window::sized(view.environment::<ReducedMotionKey>(reduced), 20.0, 100.0);

        window.set_time(0.0);

        if implicit {
            more.set(true);
        } else {
            with_animation(Animation::linear(1.0), || more.set(true));
        }

        window.set_time(0.0);
        window.set_time(0.5);

        offset(&window).y
    };

    assert_eq!(half_way(false, false), 150.0);
    assert_eq!(half_way(false, true), 150.0);
    assert_eq!(half_way(true, false), 200.0, "it is there sooner");
    assert_eq!(half_way(true, true), 200.0);
}

#[test]
fn a_view_glides_to_where_an_effect_asks_and_with_the_animation_around_it() {
    let position = ScrollPosition::new();
    let (page, watched) = (State::new(0), State::new(0));
    let mut window = Window::sized(
        ScrollView::new(square().frame(20.0, 400.0))
            .position(position.clone())
            .animation(Animation::linear(1.0), watched),
        20.0,
        100.0,
    );
    let scope = Scope::new();

    window.set_time(0.0);
    scope.run(|| {
        let position = position.clone();

        effect(move || position.scroll_to_offset(Point::new(0.0, page.get() as f32 * 100.0)));
    });
    window.step();

    // The effect runs in the animation of the change that it runs for.
    with_animation(Animation::linear(1.0), || page.set(1));
    window.step();
    window.advance(0.5);
    assert_eq!(offset(&window).y, 50.0);
    window.advance(0.5);
    assert_eq!(offset(&window).y, 100.0);

    page.set(2);
    window.step();
    assert_eq!(offset(&window).y, 200.0, "with no animation it is there");

    // What an implicit animation watches changes with it.
    batch(|| {
        watched.set(1);
        page.set(3);
    });
    window.step();
    window.advance(0.5);
    assert_eq!(offset(&window).y, 250.0);
}

#[test]
fn a_view_with_the_position_of_another_goes_on_where_that_was() {
    let position = ScrollPosition::new();
    let view = |length: f32, sticks: bool| {
        let mut window = Window::sized(
            ScrollView::new(square().frame(20.0, length))
                .position(position.clone())
                .anchor(if sticks {
                    UnitPoint::BOTTOM
                } else {
                    UnitPoint::TOP
                }),
            20.0,
            100.0,
        );

        window.step();

        window
    };

    // One that follows the end goes on with the end, which is elsewhere by now.
    assert_eq!(offset(&view(400.0, true)).y, 300.0);

    let mut window = view(500.0, true);

    assert_eq!(offset(&window).y, 400.0);

    // Scrolled back, it is not taken there.
    wheel(&mut window, 0.0, -150.0, true);
    drop(window);
    assert_eq!(offset(&view(600.0, true)).y, 250.0);
    assert_eq!(offset(&view(600.0, false)).y, 250.0);

    // A shorter one is as far as it goes.
    assert_eq!(offset(&view(200.0, false)).y, 100.0);
}

#[test]
fn a_view_that_shrinks_its_content_is_held_in_range() {
    let more = State::new(true);
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(square().frame(20.0, 200.0))
                .child(If::new(more, square().frame(20.0, 200.0))),
        ),
        20.0,
        100.0,
    );

    assert!(wheel(&mut window, 0.0, 1000.0, true));
    assert_eq!(offset(&window).y, 300.0);

    more.set(false);
    window.frame();
    window.relayout();

    assert_eq!(offset(&window).y, 100.0);
}

#[test]
fn a_scroll_position_scrolls_to_an_offset_as_far_as_the_view_scrolls() {
    let position = ScrollPosition::new();

    position.scroll_to_offset(Point::new(0.0, 120.0));

    let window = Window::sized(
        ScrollView::new(square().frame(20.0, 400.0)).position(position.clone()),
        20.0,
        100.0,
    );

    assert_eq!(offset(&window).y, 120.0, "asked before it was built");

    // It scrolls up and down only, over 300 points.
    for (asked, reached) in [
        (Point::new(50.0, 80.5), 80.5),
        (Point::new(0.0, 1000.0), 300.0),
        (Point::new(0.0, -10.0), 0.0),
        (Point::new(0.0, f32::INFINITY), 300.0),
        (Point::new(f32::NAN, f32::NAN), 0.0),
    ] {
        position.scroll_to_offset(asked);
        window.relayout();

        assert_eq!(position.offset(), Point::new(0.0, reached), "{asked:?}");
        assert!(
            near(scrolls(&window, 2.0)[0].offset.y, reached),
            "{asked:?}"
        );
    }

    with_animation(Animation::smooth(0.45), || {
        position.scroll_to_offset(Point::new(0.0, 200.0));
    });
    window.relayout();

    assert_eq!(offset(&window).y, 0.0, "it glides");
    assert_eq!(position.offset().y, 200.0, "to there");

    set_frame_time(100.0);
    assert_eq!(offset(&window).y, 200.0);
    set_frame_time(0.0);
}

#[test]
fn what_reads_the_offset_is_told_of_each_change_and_of_nothing_else() {
    let position = ScrollPosition::new();
    let more = State::new(true);
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .spacing(0.0)
                .child(square().frame(20.0, 200.0))
                .child(If::new(more, square().frame(20.0, 200.0))),
        )
        .position(position.clone()),
        20.0,
        100.0,
    );
    let scope = Scope::new();

    scope.run(|| {
        let (position, seen) = (position.clone(), seen.clone());

        effect(move || seen.borrow_mut().push(position.offset().y));
    });

    wheel(&mut window, 0.0, 30.0, true);
    window.frame();
    wheel(&mut window, 0.0, 1000.0, true);
    window.frame();

    // It is at the end already.
    wheel(&mut window, 0.0, 10.0, true);
    window.frame();
    assert_eq!(*seen.borrow(), [0.0, 30.0, 300.0]);

    // The content is 200 tall now, and the view is held in range.
    more.set(false);
    window.frame();
    window.relayout();
    window.frame();
    assert_eq!(*seen.borrow(), [0.0, 30.0, 300.0, 100.0]);
}

#[test]
fn an_offset_that_is_read_can_scroll_another_view_along() {
    let (left, right) = (ScrollPosition::new(), ScrollPosition::new());
    let side = |position: &ScrollPosition| {
        ScrollView::new(square().frame(20.0, 400.0))
            .position(position.clone())
            .frame(20.0, 100.0)
    };
    let mut window = Window::sized(
        elg_ui::HStack::new()
            .spacing(0.0)
            .child(side(&left))
            .child(side(&right)),
        40.0,
        100.0,
    );
    let scope = Scope::new();

    scope.run(|| {
        let (left, right) = (left.clone(), right.clone());

        effect(move || right.scroll_to_offset(left.offset()));
    });

    wheel(&mut window, 0.0, 70.0, true);
    window.frame();
    window.relayout();

    let drawn: Vec<f32> = scrolls(&window, 1.0)
        .iter()
        .map(|scroll| scroll.offset.y)
        .collect();

    assert_eq!(drawn, [70.0, 70.0]);
}

#[test]
fn a_position_keeps_the_offset_of_a_view_that_is_gone_to_give_it_to_the_next() {
    let position = ScrollPosition::new();
    let view = || {
        Window::sized(
            ScrollView::new(square().frame(20.0, 400.0)).position(position.clone()),
            20.0,
            100.0,
        )
    };

    {
        let mut window = view();

        wheel(&mut window, 0.0, 90.0, true);
    }

    assert_eq!(position.offset().y, 90.0);

    position.scroll_to_offset(position.offset());

    assert_eq!(offset(&view()).y, 90.0);
}

#[test]
fn a_position_finds_the_item_of_a_list_that_makes_all_of_them() {
    let position = ScrollPosition::new();
    let list = ForEach::new(
        (0..50).collect::<Vec<i32>>(),
        |row| *row,
        |_| square().frame(20.0, 20.0),
    );
    let content = VStack::new()
        .spacing(0.0)
        .child(square().frame(20.0, 60.0))
        .child(list);
    let window = Window::sized(
        ScrollView::new(content).position(position.clone()),
        20.0,
        100.0,
    );
    let asked = |ask: &dyn Fn()| {
        ask();
        window.relayout();

        // It says so before the view is drawn there.
        let told = (position.offset().y, position.visual_offset().y);
        let shown = offset(&window).y;

        assert!(near(told.0, shown) && near(told.1, shown), "{told:?}");

        shown
    };

    assert_eq!(asked(&|| position.scroll_to(10)), 260.0);
    // In sight, above, and below it.
    assert_eq!(
        asked(&|| position.scroll_to_with(12, |o| o.align(ScrollAlignment::Nearest))),
        260.0
    );
    assert_eq!(
        asked(&|| position.scroll_to_with(5, |o| o.align(ScrollAlignment::Nearest))),
        152.0
    );
    assert_eq!(
        asked(&|| position.scroll_to_with(20, |o| o.align(ScrollAlignment::Nearest))),
        388.0
    );
    // Anywhere else in the view, and with room for what covers its edge.
    assert_eq!(
        asked(&|| position.scroll_to_with(30, |o| o.align(ScrollAlignment::Center))),
        620.0
    );
    assert_eq!(
        asked(&|| position.scroll_to_with(30, |o| o.align(ScrollAlignment::End))),
        580.0
    );
    assert_eq!(
        asked(&|| position.scroll_to_with(30, |o| o.margin(24))),
        636.0
    );
    assert_eq!(
        asked(&|| position.scroll_to_with(30, |o| o.align(ScrollAlignment::End).margin(24))),
        604.0
    );
    assert_eq!(
        asked(&|| position.scroll_to_with(20, |o| o.align(ScrollAlignment::Nearest).margin(0))),
        460.0
    );
    // No further than the view scrolls.
    assert_eq!(
        asked(&|| position.scroll_to_with(0, |o| o.align(ScrollAlignment::Center))),
        20.0
    );
    assert_eq!(
        asked(&|| position.scroll_to_with(49, |o| o.align(ScrollAlignment::Center))),
        960.0
    );
    // To the middle, but only one that is not all in sight, or not with its margin.
    position.scroll_to_offset(Point::new(0.0, 390.0));
    window.relayout();
    for (key, margin, at) in [
        (17, 0, 390.0),
        (17, 11, 360.0),
        (16, 0, 360.0),
        (13, 0, 280.0),
    ] {
        assert_eq!(
            asked(&|| {
                position.scroll_to_with(key, |o| {
                    o.align(ScrollAlignment::Center)
                        .margin(margin)
                        .if_hidden(true)
                })
            }),
            at,
            "{key} {margin}"
        );
    }
    // One that is not in the list.
    position.scroll_to_offset(Point::new(0.0, 388.0));
    window.relayout();
    assert_eq!(
        asked(&|| position.scroll_to_with(80, |o| o.align(ScrollAlignment::Nearest))),
        388.0
    );
    assert_eq!(asked(&|| position.scroll_to(80)), 388.0);
    set_frame_time(0.0);
}

#[test]
fn an_item_is_found_across_a_view_that_scrolls_both_ways() {
    let position = ScrollPosition::new();
    let cards = |keys: std::ops::Range<i32>, width: f32| {
        VStack::new().spacing(0.0).child(ForEach::new(
            keys.collect::<Vec<i32>>(),
            |card| *card,
            move |_| square().frame(width, 40.0),
        ))
    };
    // A board of four columns with ten cards each, and a card below them that is as wide as all of it.
    let board = (0..4).fold(elg_ui::HStack::new().spacing(0.0), |board, column| {
        board.child(cards(column * 10..column * 10 + 10, 120.0))
    });
    let content = VStack::new()
        .spacing(0.0)
        .child(board)
        .child(cards(40..41, 480.0));
    let window = Window::sized(
        ScrollView::new(content)
            .axes(ScrollAxes::Both)
            .position(position.clone()),
        200.0,
        100.0,
    );
    let asked = |ask: &dyn Fn()| {
        ask();
        window.relayout();

        let shown = offset(&window);

        (shown.x, shown.y)
    };

    // Up to the edges that are nearer, with a margin.
    assert_eq!(
        asked(&|| position.scroll_to_with(25, |o| o.align(ScrollAlignment::Nearest))),
        (168.0, 148.0)
    );
    assert_eq!(
        asked(&|| position.scroll_to_with(13, |o| o.align(ScrollAlignment::Nearest))),
        (112.0, 112.0)
    );
    // At the top, and across no further than it takes.
    assert_eq!(asked(&|| position.scroll_to(14)), (112.0, 160.0));
    assert_eq!(asked(&|| position.scroll_to(30)), (280.0, 0.0));
    // Going across shows no more of one that is wider than the view.
    assert_eq!(
        asked(&|| position.scroll_to_with(40, |o| o.align(ScrollAlignment::Nearest))),
        (280.0, 340.0)
    );
}
