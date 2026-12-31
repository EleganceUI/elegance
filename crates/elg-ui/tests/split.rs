//! Split views and the navigation split view: panes with dividers that can be dragged.

mod common;

use common::{Window, square};
use elg_geometry::Rect;
use elg_paint::ShapeStyle;
use elg_platform::PointerButton;
use elg_reactive::{Binding, State};
use elg_render::display::{Clip, Command};
use elg_ui::{
    EventExt, HSplitView, If, IntoView, LayoutExt, Length, LifecycleExt, Placement, PointerKind,
    SplitViewOptions, StyleExt, Text, TextField, VSplitView, View,
};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn rect_near(rect: Rect, x: f32, y: f32, width: f32, height: f32) -> bool {
    near(rect.x, x) && near(rect.y, y) && near(rect.width, width) && near(rect.height, height)
}

/// A text that fills the room it is given.
fn side(name: &str) -> View {
    Text::new(name.to_owned())
        .into_view()
        .frame_with(|o| o.width(Length::Fill).height(Length::Fill))
}

fn clips(window: &Window) -> Vec<Clip> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Clip(clip) => Some(clip),
            _ => None,
        })
        .collect()
}

/// The lines that dividers draw: the rectangles that are not in a clip and not a background.
fn lines(window: &Window) -> Vec<Rect> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect),
            _ => None,
        })
        .collect()
}

#[test]
fn panes_are_side_by_side_at_their_ideal_size_and_the_last_takes_the_rest() {
    let window = Window::sized(
        HSplitView::new()
            .pane(side("Left"))
            .pane(side("Right"))
            .into_view()
            .frame(240.0, 160.0),
        240.0,
        160.0,
    );
    let clips = clips(&window);

    assert_eq!(clips.len(), 2);
    assert!(
        rect_near(clips[0].rect, 0.0, 0.0, 26.895, 160.0),
        "{:?}",
        clips[0].rect
    );
    assert!(
        rect_near(clips[1].rect, 27.895, 0.0, 212.105, 160.0),
        "{:?}",
        clips[1].rect
    );

    // The line is between them, after them.
    let lines = lines(&window);

    assert_eq!(lines.len(), 1);
    assert!(
        rect_near(lines[0], 26.895, 0.0, 1.0, 160.0),
        "{:?}",
        lines[0]
    );
}

#[test]
fn the_line_is_thicker_and_in_the_tint_while_the_pointer_is_on_the_divider() {
    let mut window = Window::sized(
        HSplitView::new()
            .pane(side("Left"))
            .pane(side("Right"))
            .into_view()
            .frame(240.0, 160.0),
        240.0,
        160.0,
    );

    window.move_to(27.4, 80.0);

    let line = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .find_map(|command| match command {
            Command::Rect(rect) => Some(rect),
            _ => None,
        })
        .unwrap();

    assert!(
        rect_near(line.rect, 25.895, 0.0, 3.0, 160.0),
        "{:?}",
        line.rect
    );
    assert!(matches!(line.fill, ShapeStyle::Color(color) if near(color.a, 0.6)));
}

#[test]
fn panes_are_one_above_the_other_in_a_vertical_split() {
    let window = Window::sized(
        VSplitView::new()
            .pane(side("Top"))
            .pane(side("Bottom"))
            .into_view()
            .frame(240.0, 160.0),
        240.0,
        160.0,
    );
    let clips = clips(&window);

    assert!(
        rect_near(clips[0].rect, 0.0, 0.0, 240.0, 20.43),
        "{:?}",
        clips[0].rect
    );
    assert!(
        rect_near(clips[1].rect, 0.0, 21.43, 240.0, 138.57),
        "{:?}",
        clips[1].rect
    );
    assert!(rect_near(lines(&window)[0], 0.0, 20.43, 240.0, 1.0));
}

#[test]
fn dragging_a_divider_moves_it_and_only_the_two_panes_next_to_it_change() {
    let mut window = Window::sized(
        HSplitView::new()
            .pane(side("A"))
            .pane(side("B"))
            .pane(side("C"))
            .into_view()
            .frame(300.0, 100.0),
        300.0,
        100.0,
    );

    let before: Vec<Rect> = clips(&window).iter().map(|clip| clip.rect).collect();

    window.move_to(before[0].max_x() + 0.5, 50.0);
    window.down(before[0].max_x() + 0.5, 50.0);
    window.move_to(before[0].max_x() + 5.5, 50.0);
    window.up(before[0].max_x() + 5.5, 50.0);
    window.relayout();

    let after: Vec<Rect> = clips(&window).iter().map(|clip| clip.rect).collect();

    assert!(
        near(after[0].width, before[0].width + 5.0),
        "{before:?} {after:?}"
    );
    assert!(near(after[1].width, before[1].width - 5.0));
    assert!(near(after[2].max_x(), before[2].max_x()));
    assert!(near(after[2].width, before[2].width));
}

#[test]
fn a_divider_cannot_be_dragged_past_what_the_panes_can_be() {
    let mut window = Window::sized(
        HSplitView::new()
            .pane(square().frame_with(|o| o.width(Length::Fill).min_width(20.0).max_width(60.0)))
            .pane(square().frame_with(|o| o.min_width(20.0)))
            .into_view()
            .frame(200.0, 50.0),
        200.0,
        50.0,
    );
    let first = clips(&window)[0].rect;

    window.move_to(first.max_x() + 0.5, 25.0);
    window.down(first.max_x() + 0.5, 25.0);
    window.move_to(first.max_x() + 100.0, 25.0);
    window.up(first.max_x() + 100.0, 25.0);
    window.relayout();

    assert!(
        near(clips(&window)[0].rect.width, 60.0),
        "{:?}",
        clips(&window)
    );
}

#[test]
fn panes_stay_in_a_split_view_that_has_no_room_for_the_least_of_each() {
    let unlimited = f32::INFINITY;
    // The room, which of the panes has a priority, and what each gets.
    for (room, first, second) in [
        // The last of equals gives way first, and the other once nothing is left of it.
        (301.0, (0.0, 200.0), (0.0, 100.0)),
        (151.0, (0.0, 150.0), (0.0, 0.0)),
        // The one that takes what is over gives way as well.
        (301.0, (1.0, 100.0), (0.0, 200.0)),
    ] {
        let across = HSplitView::new()
            .pane(h_pane("Left", 200.0, 250.0, unlimited).layout_priority(first.0))
            .pane(h_pane("Right", 200.0, 250.0, unlimited).layout_priority(second.0))
            .into_view()
            .frame(room, 100.0);
        let down = VSplitView::new()
            .pane(v_pane("Top", 200.0, 250.0, unlimited).layout_priority(first.0))
            .pane(v_pane("Bottom", 200.0, 250.0, unlimited).layout_priority(second.0))
            .into_view()
            .frame(100.0, room);
        let (across, down) = (
            Window::sized(across, room, 100.0),
            Window::sized(down, 100.0, room),
        );

        assert_eq!(widths(&across), [first.1, second.1], "in {room}");
        assert_eq!(heights(&down), [first.1, second.1], "in {room}");
        assert!(near(clips(&across)[0].rect.x, 0.0), "in {room}");
        assert!(near(clips(&down)[0].rect.y, 0.0), "in {room}");
    }
}

#[test]
fn a_pane_that_is_cut_off_takes_no_press_from_the_one_beside_it() {
    let (left, right) = (State::new(0), State::new(0));
    let pane = |count: State<i32>| {
        square()
            .frame_with(|o| o.width(Length::Fill).min_width(200.0).height(Length::Fill))
            .on_click(move |_| count.set(count.peek() + 1))
    };
    let mut window = Window::sized(
        HSplitView::new()
            .pane(pane(left).layout_priority(1.0))
            .pane(pane(right))
            .into_view()
            .frame(301.0, 100.0),
        301.0,
        100.0,
    );

    // The left one is given 100 and laid out over 200.
    for x in [50.0, 150.0] {
        window.move_to(x, 50.0);
        window.down(x, 50.0);
        window.up(x, 50.0);
    }

    assert_eq!((left.peek(), right.peek()), (1, 1));
}

#[test]
fn a_pane_keeps_its_given_size_for_when_there_is_room_again() {
    let (size, room) = (State::new(Some(240.0)), State::new(301.0));
    let mut window = Window::sized(
        HSplitView::new()
            .pane(h_pane("Left", 200.0, 200.0, f32::INFINITY).pane_size(size))
            .pane(h_pane("Right", 200.0, 200.0, f32::INFINITY))
            .into_view()
            .frame(room, 100.0),
        601.0,
        100.0,
    );

    assert_eq!(widths(&window), [200.0, 100.0]);

    room.set(601.0);
    settle(&mut window);

    assert_eq!(widths(&window), [240.0, 360.0]);
    assert_eq!(size.peek(), Some(240.0));
}

#[test]
fn the_line_takes_its_thickness_between_the_panes() {
    for thickness in [1.0, 0.0, 6.0] {
        let window = Window::sized(
            HSplitView::new()
                .options(SplitViewOptions {
                    thickness,
                    ..SplitViewOptions::default()
                })
                .pane(side("A"))
                .pane(side("B").layout_priority(1.0))
                .into_view()
                .frame(300.0, 100.0),
            300.0,
            100.0,
        );
        let clips = clips(&window);

        assert!(
            near(clips[1].rect.x - clips[0].rect.max_x(), thickness),
            "{thickness}: {:?}",
            clips
        );
    }
}

/// A sidebar that `shown` hides, with a background, and a detail that takes the rest.
fn toggled_split(shown: &elg_reactive::State<bool>) -> Window {
    Window::sized(
        HSplitView::new()
            .pane(sidebar().pane_visible(*shown))
            .pane(side("Detail").layout_priority(1.0))
            .into_view()
            .frame(520.0, 160.0),
        520.0,
        160.0,
    )
}

fn sidebar() -> View {
    h_pane("Sidebar", 180.0, 240.0, 360.0).background(common::black())
}

/// Where the background of the sidebar is drawn, whatever it is clipped to.
fn sidebar_drawn(window: &Window) -> Option<Rect> {
    clips(window)
        .iter()
        .flat_map(|clip| &clip.children)
        .find_map(|command| match command {
            Command::Rect(rect) if near(rect.rect.width, 240.0) => Some(rect.rect),
            _ => None,
        })
}

#[test]
fn a_hidden_sidebar_gives_its_width_to_the_others() {
    let visible = elg_reactive::State::new(true);
    let mut window = toggled_split(&visible);

    assert_eq!(widths(&window), [240.0, 279.0]);

    visible.set(false);
    settle(&mut window);

    assert_eq!(widths(&window), [520.0]);
}

/// What the app does for a frame: the effects, then the layout under their animation.
fn animated_frame(window: &mut Window) {
    window.frame();

    let scope = elg_animation::LayoutAnimationScope::new(elg_animation::take_flush_animation());

    window.relayout();
    drop(scope);
    elg_reactive::end_update();
}

#[test]
fn the_sidebar_slides_out_while_the_detail_takes_its_width_when_it_is_hidden_inside_an_animation() {
    use elg_animation::{Animation, set_frame_time, with_animation};

    set_frame_time(100.0);

    let shown = elg_reactive::State::new(true);
    let mut window = toggled_split(&shown);

    animated_frame(&mut window);

    with_animation(Animation::linear(1.0), || shown.set(false));
    animated_frame(&mut window);
    set_frame_time(100.5);

    let drawn = clips(&window);

    // The sidebar is still drawn, half way out to the left: 120 of its 240 are left of the window.
    let sidebar = sidebar_drawn(&window).expect("the sidebar is still drawn");

    assert!(near(sidebar.x, -120.0), "{sidebar:?}");
    assert!(rect_near(drawn[0].rect, 0.0, 0.0, 120.0, 160.0));

    // The detail is half way from where it was to the left edge.
    let detail = drawn.last().unwrap().rect;

    assert!(detail.x > 100.0 && detail.x < 241.0, "{detail:?}");

    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    animated_frame(&mut window);

    let settled = clips(&window);

    assert_eq!(settled.len(), 1, "only the detail is left");
    assert!(near(settled[0].rect.x, 0.0), "{:?}", settled[0].rect);

    set_frame_time(0.0);
}

#[test]
fn the_sidebar_slides_in_while_the_detail_gives_up_its_width_when_it_is_shown_inside_an_animation()
{
    use elg_animation::{Animation, set_frame_time, with_animation};

    set_frame_time(100.0);

    let shown = elg_reactive::State::new(false);
    let mut window = toggled_split(&shown);

    animated_frame(&mut window);

    with_animation(Animation::linear(1.0), || shown.set(true));
    animated_frame(&mut window);
    set_frame_time(100.5);

    // It is half way in from the left, and the detail is half way to where it goes, with the divider at its start.
    let sidebar = sidebar_drawn(&window).expect("the sidebar is drawn");

    assert!(near(sidebar.x, -120.0), "{sidebar:?}");

    let detail = clips(&window).last().unwrap().rect;

    assert!(detail.x > 100.0 && detail.x < 241.0, "{detail:?}");
    assert!(near(lines(&window)[0].x, detail.x - 1.0), "{detail:?}");

    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    animated_frame(&mut window);

    let settled = clips(&window);

    assert_eq!(settled.len(), 2);
    assert!(near(settled[0].rect.x, 0.0) && near(settled[1].rect.x, 241.0));

    set_frame_time(0.0);
}

/// The clips of the panes half way through a change that hides one of three.
fn half_hidden(hidden: usize) -> Vec<Rect> {
    use elg_animation::{Animation, set_frame_time, with_animation};

    set_frame_time(100.0);

    let shown = State::new(true);
    let split = (0..3).fold(HSplitView::new(), |split, index| {
        let pane = h_pane("Pane", 50.0, 100.0, f32::INFINITY);

        split.pane(if index == hidden {
            pane.pane_visible(shown)
        } else {
            pane
        })
    });
    let mut window = Window::sized(split.into_view().frame(302.0, 100.0), 302.0, 100.0);

    animated_frame(&mut window);
    with_animation(Animation::linear(1.0), || shown.set(false));
    animated_frame(&mut window);
    set_frame_time(100.5);

    let mut drawn: Vec<Rect> = clips(&window).iter().map(|clip| clip.rect).collect();

    drawn.sort_by(|a, b| a.x.total_cmp(&b.x));

    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    animated_frame(&mut window);

    assert_eq!(clips(&window).len(), 2, "it is out of sight");

    set_frame_time(0.0);

    drawn
}

#[test]
fn a_pane_that_slides_out_is_seen_only_between_those_beside_it() {
    for hidden in 0..3 {
        let drawn = half_hidden(hidden);

        assert_eq!(drawn.len(), 3, "pane {hidden}: {drawn:?}");
        assert!(near(drawn[0].x, 0.0), "pane {hidden}: {drawn:?}");
        assert!(near(drawn[2].max_x(), 302.0), "pane {hidden}: {drawn:?}");
        assert!(
            drawn[0].max_x() <= drawn[1].x + 0.01 && drawn[1].max_x() <= drawn[2].x + 0.01,
            "pane {hidden}: {drawn:?}"
        );
        assert!(
            drawn[hidden].width > 20.0 && drawn[hidden].width < 80.0,
            "pane {hidden}: {drawn:?}"
        );
    }
}

#[test]
fn a_sidebar_that_was_dragged_and_is_shown_again_keeps_its_width() {
    let shown = elg_reactive::State::new(true);
    let mut window = toggled_split(&shown);

    // Dragged from 240 to 300.
    window.move_to(240.5, 50.0);
    window.down(240.5, 50.0);
    window.move_to(300.5, 50.0);
    window.up(300.5, 50.0);
    window.frame();
    window.relayout();

    assert!(
        near(clips(&window)[0].rect.width, 300.0),
        "{:?}",
        clips(&window)[0].rect
    );

    shown.set(false);
    window.frame();
    window.relayout();
    shown.set(true);
    window.frame();
    window.relayout();

    assert!(
        near(clips(&window)[0].rect.width, 300.0),
        "{:?}",
        clips(&window)[0].rect
    );
}

/// The widths of the panes, from the first.
fn widths(window: &Window) -> Vec<f32> {
    clips(window).iter().map(|clip| clip.rect.width).collect()
}

/// Lays the window out again after what changed, as the app does.
fn settle(window: &mut Window) {
    window.frame();
    window.relayout();
}

/// Presses the divider after the first pane, moves it by `offset` and lets go.
fn drag_first_divider(window: &mut Window, offset: f32) {
    let start = clips(window)[0].rect.max_x() + 0.5;

    window.move_to(start, 50.0);
    window.down(start, 50.0);
    window.move_to(start + offset, 50.0);
    window.up(start + offset, 50.0);
    settle(window);
}

#[test]
fn a_pane_has_the_size_it_is_given_and_its_ideal_one_when_that_is_none() {
    let size = State::new(Some(120.0));
    let mut window = Window::sized(
        HSplitView::new()
            .pane(side("Left").pane_size(size))
            .pane(side("Right"))
            .into_view()
            .frame(301.0, 100.0),
        301.0,
        100.0,
    );

    assert_eq!(widths(&window), [120.0, 180.0]);

    size.set(Some(80.0));
    settle(&mut window);
    assert_eq!(widths(&window), [80.0, 220.0]);

    for none in [None, Some(f32::NAN), Some(f32::INFINITY)] {
        size.set(none);
        settle(&mut window);
        assert!(near(widths(&window)[0], 26.895), "{:?}", widths(&window));
    }
}

#[test]
fn dragging_a_divider_writes_the_sizes_of_the_panes_next_to_it_as_they_can_be() {
    let sizes = [100.0, 100.0, 100.0].map(|size| State::new(Some(size)));
    let pane = |index: usize| {
        side("Pane")
            .frame_with(|o| o.width(Length::Fill).min_width(60.0))
            .pane_size(sizes[index])
    };
    let mut window = Window::sized(
        HSplitView::new()
            .pane(pane(0))
            .pane(pane(1))
            .pane(pane(2))
            .into_view()
            .frame(302.0, 100.0),
        302.0,
        100.0,
    );

    drag_first_divider(&mut window, 25.0);

    assert_eq!(
        sizes.map(|size| size.get()),
        [Some(125.0), Some(75.0), Some(100.0)]
    );
    assert_eq!(widths(&window), [125.0, 75.0, 100.0]);

    // The second pane is at least 60 wide.
    drag_first_divider(&mut window, 200.0);

    assert_eq!(
        sizes.map(|size| size.get()),
        [Some(140.0), Some(60.0), Some(100.0)]
    );
}

#[test]
fn the_limits_that_a_pane_is_given_count_and_not_what_its_content_can_be() {
    let size = State::new(None);
    let limited = |content: View| {
        let mut window = Window::sized(
            HSplitView::new()
                .pane(content.pane_size_with(size, |o| o.min(60.0).max(120.0)))
                .pane(side("Right"))
                .into_view()
                .frame(301.0, 100.0),
            301.0,
            100.0,
        );
        let mut seen = vec![widths(&window)[0]];

        for offset in [200.0, -100.0] {
            drag_first_divider(&mut window, offset);
            seen.push(widths(&window)[0]);
        }

        size.set(None);

        seen
    };

    // One that would be smaller, one that could be larger, and one that cannot be as small.
    assert_eq!(limited(square()), [60.0, 120.0, 60.0]);
    assert_eq!(limited(side("Left")), [60.0, 120.0, 60.0]);
    assert_eq!(
        limited(h_pane("Left", 90.0, 200.0, f32::INFINITY)),
        [120.0, 120.0, 60.0]
    );
}

#[test]
fn a_pane_without_a_size_of_its_own_has_limits_and_its_content_gives_way_with_it() {
    let size = State::new(Some(100.0));
    let main = side("Main").pane_size_with(|| None, |o| o.min(200.0));
    let split = HSplitView::new()
        .pane(side("Left").pane_size_with(size, |o| o.min(100.0)))
        .pane(main.layout_priority(1.0))
        .into_view()
        .frame(Length::Fill, Length::Fill);
    let mut window = Window::sized(split, 401.0, 100.0);

    assert_eq!(widths(&window), [100.0, 300.0]);

    drag_first_divider(&mut window, 200.0);
    assert_eq!(widths(&window), [200.0, 200.0]);

    // With no room for the least of each it is narrower than that, and so is what is in it.
    window.resize(251.0, 100.0);
    settle(&mut window);
    assert_eq!(widths(&window), [100.0, 150.0]);
}

#[test]
fn a_pane_follows_the_state_that_its_limits_read() {
    let (min, max) = (State::new(50.0), State::new(400.0));
    let size = State::new(Some(200.0));
    let mut window = Window::sized(
        HSplitView::new()
            .pane(side("Left").pane_size_with(size, |o| o.min(min).max(move || max.get() / 2.0)))
            .pane(side("Right"))
            .into_view()
            .frame(301.0, 100.0),
        301.0,
        100.0,
    );

    assert_eq!(widths(&window), [200.0, 100.0]);

    max.set(300.0);
    settle(&mut window);
    assert_eq!(widths(&window), [150.0, 150.0]);

    // The least wins over the most.
    min.set(180.0);
    settle(&mut window);
    assert_eq!(widths(&window), [180.0, 120.0]);

    // What the app gave is kept.
    min.set(f32::NAN);
    max.set(f32::INFINITY);
    settle(&mut window);
    assert_eq!(widths(&window), [200.0, 100.0]);
    assert_eq!(size.peek(), Some(200.0));
}

#[test]
fn what_an_app_makes_of_a_dragged_size_is_the_size() {
    let size = State::new(Some(100.0));
    let in_tens = Binding::new(
        move || size.get(),
        move |dragged: Option<f32>| size.set(dragged.map(|size| (size / 10.0).round() * 10.0)),
    );
    let mut window = Window::sized(
        HSplitView::new()
            .pane(side("Left").pane_size(in_tens))
            .pane(side("Right"))
            .into_view()
            .frame(301.0, 100.0),
        301.0,
        100.0,
    );

    drag_first_divider(&mut window, 23.0);

    assert_eq!(size.get(), Some(120.0));
    assert_eq!(widths(&window), [120.0, 180.0]);
}

#[test]
fn room_that_a_window_gains_or_loses_is_not_written() {
    let left = State::new(Some(100.0));
    let right = State::new(Some(100.0));
    let window = Window::sized(
        HSplitView::new()
            .pane(side("Left").pane_size(left))
            .pane(side("Right").pane_size(right)),
        301.0,
        100.0,
    );

    assert_eq!(widths(&window), [100.0, 200.0]);
    assert_eq!((left.get(), right.get()), (Some(100.0), Some(100.0)));
}

#[test]
fn a_pane_that_is_hidden_and_shown_again_has_the_size_that_it_was_dragged_to() {
    let shown = State::new(true);
    let size = State::new(None);
    let mut window = Window::sized(
        HSplitView::new()
            .pane(If::new(shown, side("Left").pane_size(size)))
            .pane(side("Right"))
            .into_view()
            .frame(301.0, 100.0),
        301.0,
        100.0,
    );
    let ideal = widths(&window)[0];

    drag_first_divider(&mut window, 40.0);
    assert!(near(widths(&window)[0], ideal + 40.0));

    shown.set(false);
    settle(&mut window);
    assert_eq!(widths(&window), [301.0]);

    shown.set(true);
    settle(&mut window);
    assert!(
        near(widths(&window)[0], ideal + 40.0),
        "{:?}",
        widths(&window)
    );
}

/// The heights of the panes, from the top.
fn heights(window: &Window) -> Vec<f32> {
    clips(window).iter().map(|clip| clip.rect.height).collect()
}

/// A horizontal pane with fixed min, ideal, and max widths.
fn h_pane(name: &str, min: f32, ideal: f32, max: f32) -> View {
    side(name).frame_with(|o| {
        o.width(Length::Fill)
            .min_width(min)
            .ideal_width(ideal)
            .max_width(max)
            .height(Length::Fill)
    })
}

/// A vertical pane with fixed min, ideal, and max heights.
fn v_pane(name: &str, min: f32, ideal: f32, max: f32) -> View {
    side(name).frame_with(|o| {
        o.height(Length::Fill)
            .min_height(min)
            .ideal_height(ideal)
            .max_height(max)
            .width(Length::Fill)
    })
}

/// Presses the divider after the top pane, moves it vertically by `offset`, and lets go.
fn drag_first_v_divider(window: &mut Window, offset: f32) {
    let start = clips(window)[0].rect.max_y() + 0.5;

    window.move_to(50.0, start);
    window.down(50.0, start);
    window.move_to(50.0, start + offset);
    window.up(50.0, start + offset);
    settle(window);
}

#[test]
fn dragging_a_horizontal_divider_well_below_min_closes_the_pane_and_restores_its_size_on_reopen() {
    let shown = State::new(true);
    let size = State::new(None);
    let mut window = Window::sized(
        HSplitView::new()
            .pane(
                h_pane("Left", 100.0, 200.0, 320.0)
                    .pane_size(size)
                    .pane_visible(shown),
            )
            .pane(h_pane("Right", 100.0, 200.0, f32::INFINITY))
            .into_view()
            .frame(501.0, 120.0),
        501.0,
        120.0,
    );

    // Resize the pane from 200 to 260 first.
    drag_first_divider(&mut window, 60.0);
    assert_eq!(widths(&window), [260.0, 240.0]);
    assert_eq!(size.get(), Some(260.0));

    // Drag past min (100) to 70 (still above collapse threshold 50): pane stays open at min.
    window.move_to(260.5, 60.0);
    window.down(260.5, 60.0);
    window.move_to(70.5, 60.0);
    settle(&mut window);

    assert!(shown.get());
    assert_eq!(widths(&window), [100.0, 400.0]);

    // Continue dragging well past min to 40 (below threshold 50): pane closes.
    window.move_to(40.5, 60.0);
    settle(&mut window);

    assert!(!shown.get());
    assert_eq!(widths(&window), [501.0]);
    assert!(lines(&window).is_empty());

    // Releasing keeps it closed and preserves its pre-drag size (260, not min 100).
    window.up(40.5, 60.0);
    settle(&mut window);

    assert!(!shown.get());
    assert_eq!(widths(&window), [501.0]);
    assert_eq!(size.get(), Some(260.0));

    // Reopening restores the 260 width it had before it closed.
    shown.set(true);
    settle(&mut window);

    assert_eq!(widths(&window), [260.0, 240.0]);
}

#[test]
fn dragging_a_horizontal_divider_back_in_the_same_drag_reopens_the_pane() {
    let shown = State::new(true);
    let mut window = Window::sized(
        HSplitView::new()
            .pane(h_pane("Left", 100.0, 200.0, 320.0).pane_visible(shown))
            .pane(h_pane("Right", 100.0, 200.0, f32::INFINITY))
            .into_view()
            .frame(501.0, 120.0),
        501.0,
        120.0,
    );

    window.move_to(200.5, 60.0);
    window.down(200.5, 60.0);
    window.move_to(30.5, 60.0);
    settle(&mut window);

    assert!(!shown.get());
    assert_eq!(widths(&window), [501.0]);

    // Drag back above the threshold during the same press: pane reopens smoothly.
    window.move_to(140.5, 60.0);
    settle(&mut window);

    assert!(shown.get());
    assert_eq!(widths(&window), [140.0, 360.0]);

    window.up(140.5, 60.0);
    settle(&mut window);

    assert!(shown.get());
    assert_eq!(widths(&window), [140.0, 360.0]);
}

#[test]
fn dragging_a_vertical_divider_closes_reopens_in_same_drag_and_restores_size() {
    let shown = State::new(true);
    let mut window = Window::sized(
        VSplitView::new()
            .pane(v_pane("Top", 100.0, 200.0, 320.0).pane_visible(shown))
            .pane(v_pane("Bottom", 100.0, 200.0, f32::INFINITY))
            .into_view()
            .frame(120.0, 501.0),
        120.0,
        501.0,
    );

    // Drag top pane from 200 to 250 first.
    drag_first_v_divider(&mut window, 50.0);
    assert_eq!(heights(&window), [250.0, 250.0]);

    // Drag past threshold (50) to close, then back in the same drag to reopen at 160.
    window.move_to(60.0, 250.5);
    window.down(60.0, 250.5);
    window.move_to(60.0, 30.5);
    settle(&mut window);

    assert!(!shown.get());
    assert_eq!(heights(&window), [501.0]);

    window.move_to(60.0, 160.5);
    settle(&mut window);

    assert!(shown.get());
    assert_eq!(heights(&window), [160.0, 340.0]);

    // Collapse again in the same drag and release.
    window.move_to(60.0, 20.5);
    settle(&mut window);
    window.up(60.0, 20.5);
    settle(&mut window);

    assert!(!shown.get());
    assert_eq!(heights(&window), [501.0]);

    // Reopening restores the 250 height from before the closing drag.
    shown.set(true);
    settle(&mut window);

    assert_eq!(heights(&window), [250.0, 250.0]);
}

#[test]
fn dragging_toward_a_trailing_closable_pane_closes_and_reopens_it_on_both_axes() {
    // Trailing (right) pane in an HSplitView.
    let right_shown = State::new(true);
    let mut h_window = Window::sized(
        HSplitView::new()
            .pane(h_pane("Left", 100.0, 200.0, f32::INFINITY))
            .pane(h_pane("Right", 100.0, 200.0, 320.0).pane_visible(right_shown))
            .into_view()
            .frame(501.0, 120.0),
        501.0,
        120.0,
    );

    // Drag right pane to 240 (left = 260).
    drag_first_divider(&mut h_window, 60.0);
    assert_eq!(widths(&h_window), [260.0, 240.0]);

    // Drag right to x = 470.5 (right pane proposed = 30 < 50): closes right pane.
    window_drag_horizontal(&mut h_window, 260.5, 470.5);
    assert!(!right_shown.get());
    assert_eq!(widths(&h_window), [501.0]);

    // Reopen: restores right pane's 240 width.
    right_shown.set(true);
    settle(&mut h_window);
    assert_eq!(widths(&h_window), [260.0, 240.0]);

    // Trailing (bottom) pane in a VSplitView.
    let bottom_shown = State::new(true);
    let mut v_window = Window::sized(
        VSplitView::new()
            .pane(v_pane("Top", 100.0, 200.0, f32::INFINITY))
            .pane(v_pane("Bottom", 100.0, 200.0, 320.0).pane_visible(bottom_shown))
            .into_view()
            .frame(120.0, 501.0),
        120.0,
        501.0,
    );

    // Drag bottom pane to 220 (top = 280).
    drag_first_v_divider(&mut v_window, 80.0);
    assert_eq!(heights(&v_window), [280.0, 220.0]);

    // Drag down to y = 470.5 (bottom proposed = 30 < 50): closes bottom pane.
    v_window.move_to(60.0, 280.5);
    v_window.down(60.0, 280.5);
    v_window.move_to(60.0, 470.5);
    settle(&mut v_window);
    assert!(!bottom_shown.get());
    assert_eq!(heights(&v_window), [501.0]);

    // Drag back up in the same drag to y = 320.5 (bottom = 180): reopens.
    v_window.move_to(60.0, 320.5);
    settle(&mut v_window);
    assert!(bottom_shown.get());
    assert_eq!(heights(&v_window), [320.0, 180.0]);
    v_window.up(60.0, 320.5);
    settle(&mut v_window);
}

fn window_drag_horizontal(window: &mut Window, from: f32, to: f32) {
    window.move_to(from, 60.0);
    window.down(from, 60.0);
    window.move_to(to, 60.0);
    settle(window);
    window.up(to, 60.0);
    settle(window);
}

#[test]
fn read_only_pane_visible_binding_stays_open_at_minimum_when_dragged_past_threshold() {
    let readonly = Binding::read_only(|| true);
    let mut window = Window::sized(
        HSplitView::new()
            .pane(h_pane("Left", 100.0, 200.0, 320.0).pane_visible(readonly))
            .pane(h_pane("Right", 100.0, 200.0, f32::INFINITY))
            .into_view()
            .frame(501.0, 120.0),
        501.0,
        120.0,
    );

    window_drag_horizontal(&mut window, 200.5, 20.5);

    assert_eq!(widths(&window), [100.0, 400.0]);
}

#[test]
fn non_closable_panes_still_stop_at_minimum_when_dragged_far_past_it() {
    let mut window = Window::sized(
        HSplitView::new()
            .pane(h_pane("Left", 100.0, 200.0, 320.0))
            .pane(h_pane("Right", 100.0, 200.0, f32::INFINITY))
            .into_view()
            .frame(501.0, 120.0),
        501.0,
        120.0,
    );

    window_drag_horizontal(&mut window, 200.5, 10.5);

    assert_eq!(widths(&window), [100.0, 400.0]);
}

#[test]
fn a_navigation_split_view_sidebar_can_be_closed_and_reopened_by_dragging_its_divider() {
    let shown = State::new(true);
    let mut window = toggled_split(&shown);

    // Drag sidebar from ideal 240 to 290.
    window.move_to(240.5, 50.0);
    window.down(240.5, 50.0);
    window.move_to(290.5, 50.0);
    window.up(290.5, 50.0);
    settle(&mut window);
    assert_eq!(widths(&window), [290.0, 229.0]);

    // Drag past half of sidebar's min (180 / 2 = 90) to 60: closes sidebar.
    window.move_to(290.5, 50.0);
    window.down(290.5, 50.0);
    window.move_to(60.5, 50.0);
    settle(&mut window);

    assert!(!shown.get());
    assert_eq!(widths(&window), [520.0]);

    // Drag back in the same drag to 210: reopens sidebar.
    window.move_to(210.5, 50.0);
    settle(&mut window);

    assert!(shown.get());
    assert_eq!(widths(&window), [210.0, 309.0]);

    // Collapse again and release.
    window.move_to(50.5, 50.0);
    settle(&mut window);
    window.up(50.5, 50.0);
    settle(&mut window);

    assert!(!shown.get());
    assert_eq!(widths(&window), [520.0]);

    // Reopen via binding: restores the 290 width from before the closing drag.
    shown.set(true);
    settle(&mut window);

    assert_eq!(widths(&window), [290.0, 229.0]);
}

#[test]
fn double_clicking_a_divider_resets_the_panes_beside_it_to_their_ideal_sizes_on_both_axes() {
    // Horizontal split with three panes: double-clicking the first divider resets panes 0 and 1,
    // leaving pane 2 untouched.
    let sizes = [State::new(None), State::new(None), State::new(Some(140.0))];
    let mut h_window = Window::sized(
        HSplitView::new()
            .pane(h_pane("A", 60.0, 120.0, 300.0).pane_size(sizes[0]))
            .pane(h_pane("B", 60.0, 140.0, 300.0).pane_size(sizes[1]))
            .pane(h_pane("C", 60.0, 100.0, f32::INFINITY).pane_size(sizes[2]))
            .into_view()
            .frame(402.0, 100.0),
        402.0,
        100.0,
    );

    assert_eq!(widths(&h_window), [120.0, 140.0, 140.0]);

    // Drag the first divider +40: A = 160, B = 100, C stays 140.
    drag_first_divider(&mut h_window, 40.0);
    assert_eq!(widths(&h_window), [160.0, 100.0, 140.0]);
    assert_eq!(
        sizes.map(|s| s.get()),
        [Some(160.0), Some(100.0), Some(140.0)]
    );

    // Double-click the first divider at x = 160.5.
    h_window.move_to(160.5, 50.0);
    h_window.button(PointerKind::Down, 160.5, 50.0, PointerButton::Left, 2);
    h_window.button(PointerKind::Up, 160.5, 50.0, PointerButton::Left, 2);
    settle(&mut h_window);

    assert_eq!(sizes.map(|s| s.get()), [None, None, Some(140.0)]);
    assert_eq!(widths(&h_window), [120.0, 140.0, 140.0]);

    // Vertical split: double-click resets both panes to their ideal heights.
    let v_sizes = [State::new(None), State::new(None)];
    let mut v_window = Window::sized(
        VSplitView::new()
            .pane(v_pane("Top", 60.0, 150.0, 300.0).pane_size(v_sizes[0]))
            .pane(v_pane("Bottom", 60.0, 150.0, f32::INFINITY).pane_size(v_sizes[1]))
            .into_view()
            .frame(100.0, 401.0),
        100.0,
        401.0,
    );

    assert_eq!(heights(&v_window), [150.0, 250.0]);

    drag_first_v_divider(&mut v_window, 60.0);
    assert_eq!(heights(&v_window), [210.0, 190.0]);
    assert_eq!(v_sizes.map(|s| s.get()), [Some(210.0), Some(190.0)]);

    v_window.move_to(50.0, 210.5);
    v_window.button(PointerKind::Down, 50.0, 210.5, PointerButton::Left, 2);
    v_window.button(PointerKind::Up, 50.0, 210.5, PointerButton::Left, 2);
    settle(&mut v_window);

    assert_eq!(v_sizes.map(|s| s.get()), [None, None]);
    assert_eq!(heights(&v_window), [150.0, 250.0]);
}

#[test]
fn a_closed_pane_is_excluded_from_hit_testing_and_accessibility() {
    let shown = State::new(true);
    let mut window = Window::sized(
        HSplitView::new()
            .pane(h_pane("HiddenPane", 100.0, 200.0, 300.0).pane_visible(shown))
            .pane(h_pane("VisiblePane", 100.0, 200.0, f32::INFINITY))
            .into_view()
            .frame(401.0, 100.0),
        401.0,
        100.0,
    );

    let names = |window: &Window| -> Vec<String> {
        let access = elg_ui::build_accessibility_tree(
            &window.tree,
            window.root,
            "",
            elg_geometry::Size::new(401.0, 100.0),
            None,
        );
        access
            .nodes
            .into_iter()
            .map(|node| node.info.label)
            .collect()
    };

    assert!(names(&window).iter().any(|l| l == "HiddenPane"));
    assert!(names(&window).iter().any(|l| l == "VisiblePane"));

    shown.set(false);
    settle(&mut window);

    assert!(!names(&window).iter().any(|l| l == "HiddenPane"));
    assert!(names(&window).iter().any(|l| l == "VisiblePane"));
    assert_eq!(widths(&window), [401.0]);
}

#[test]
fn what_is_in_a_pane_that_opens_can_have_focus_at_once() {
    // The field is there all the time and is asked for as the pane opens, or is made then and asks for itself.
    for is_made_anew in [false, true] {
        let shown = State::new(false);
        let writes = State::new(false);
        let name = State::new(String::new());
        let field = TextField::new("Name", name)
            .into_view()
            .focused(writes.binding());
        let content = if is_made_anew {
            If::new(shown, field.on_appear(move || writes.set(true))).into_view()
        } else {
            field
        };
        let mut window = Window::sized(
            HSplitView::new()
                .pane(side("Work"))
                .pane(
                    content
                        .frame_with(|o| o.width(Length::Fill).height(Length::Fill))
                        .pane_visible(shown),
                )
                .into_view()
                .frame(401.0, 100.0),
            401.0,
            100.0,
        );

        window.settle(4);
        shown.set(true);

        if !is_made_anew {
            writes.set(true);
        }

        window.settle(4);
        window.type_text("Ada");
        assert_eq!(name.get(), "Ada", "made anew: {is_made_anew}");

        // It leaves with the pane, as before.
        shown.set(false);
        window.settle(4);
        assert_eq!(window.focus.focused(), None);
        window.type_text("!");
        assert_eq!(name.get(), "Ada", "made anew: {is_made_anew}");
    }
}
