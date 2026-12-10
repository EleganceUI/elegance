//! Split views and the navigation split view: panes with dividers that can be dragged.

mod common;

use common::{Window, square};
use elg_display::{Clip, Command};
use elg_geometry::Rect;
use elg_paint::ShapeStyle;
use elg_ui::FlexibleFrameOptions;
use elg_ui::{
    HSplitView, IntoView, NavigationSplitView, NavigationSplitViewOptions, SplitViewOptions, Text,
    VSplitView, View, ViewExt,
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
        .frame_flexible(FlexibleFrameOptions {
            max_width: Some(f32::INFINITY),
            max_height: Some(f32::INFINITY),
            ..FlexibleFrameOptions::default()
        })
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
            .child(side("Left"))
            .child(side("Right"))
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
            .child(side("Left"))
            .child(side("Right"))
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
            .child(side("Top"))
            .child(side("Bottom"))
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
            .child(side("A"))
            .child(side("B"))
            .child(side("C"))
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
            .child(square().frame_flexible(FlexibleFrameOptions {
                min_width: Some(20.0),
                max_width: Some(60.0),
                ..FlexibleFrameOptions::default()
            }))
            .child(square().frame_flexible(FlexibleFrameOptions {
                min_width: Some(20.0),
                ..FlexibleFrameOptions::default()
            }))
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
fn the_line_takes_its_thickness_between_the_panes() {
    for thickness in [1.0, 0.0, 6.0] {
        let window = Window::sized(
            HSplitView::new()
                .options(SplitViewOptions {
                    thickness,
                    ..SplitViewOptions::default()
                })
                .child(side("A"))
                .child(side("B").layout_priority(1.0))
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

#[test]
fn a_navigation_split_view_has_a_sidebar_of_its_ideal_width_and_the_detail_takes_the_rest() {
    let window = Window::sized(
        NavigationSplitView::two(
            side("Sidebar"),
            side("Detail"),
            NavigationSplitViewOptions::default(),
        )
        .frame(520.0, 160.0),
        520.0,
        160.0,
    );
    let clips = clips(&window);

    assert!(
        rect_near(clips[0].rect, 0.0, 0.0, 240.0, 160.0),
        "{:?}",
        clips[0].rect
    );
    assert!(
        rect_near(clips[1].rect, 241.0, 0.0, 279.0, 160.0),
        "{:?}",
        clips[1].rect
    );
    assert!(rect_near(
        lines(&window).last().copied().unwrap(),
        240.0,
        0.0,
        1.0,
        160.0
    ));

    // The sidebar has a background of the surface colour.
    let Command::Rect(background) = &clips[0].children[0] else {
        panic!("{:?}", clips[0].children);
    };

    assert!(rect_near(background.rect, 0.0, 0.0, 240.0, 160.0));
}

#[test]
fn a_navigation_split_view_of_three_columns_has_each_at_its_ideal_and_the_detail_the_rest() {
    let window = Window::sized(
        NavigationSplitView::three(
            side("Sidebar"),
            side("Content"),
            side("Detail"),
            NavigationSplitViewOptions::default(),
        )
        .frame(800.0, 160.0),
        800.0,
        160.0,
    );
    let clips = clips(&window);

    assert!(
        rect_near(clips[0].rect, 0.0, 0.0, 240.0, 160.0),
        "{:?}",
        clips[0].rect
    );
    assert!(
        rect_near(clips[1].rect, 241.0, 0.0, 300.0, 160.0),
        "{:?}",
        clips[1].rect
    );
    assert!(
        rect_near(clips[2].rect, 542.0, 0.0, 258.0, 160.0),
        "{:?}",
        clips[2].rect
    );

    let lines = lines(&window);

    assert!(
        lines
            .iter()
            .any(|line| rect_near(*line, 240.0, 0.0, 1.0, 160.0))
    );
    assert!(
        lines
            .iter()
            .any(|line| rect_near(*line, 541.0, 0.0, 1.0, 160.0))
    );
}

#[test]
fn a_hidden_sidebar_gives_its_width_to_the_others() {
    let visible = elg_reactive::State::new(true);
    let mut window = Window::sized(
        NavigationSplitView::two(
            side("Sidebar"),
            side("Detail"),
            NavigationSplitViewOptions {
                sidebar_visible: Some(elg_ui::IntoProp::into_prop(visible.clone())),
                ..NavigationSplitViewOptions::default()
            },
        )
        .frame(520.0, 160.0),
        520.0,
        160.0,
    );

    assert_eq!(clips(&window).len(), 2);

    visible.set(false);
    window.frame();
    window.relayout();
    window.relayout();

    let clips = clips(&window);

    assert_eq!(clips.len(), 1);
    assert!(near(clips[0].rect.width, 520.0), "{:?}", clips[0].rect);
}

fn toggled_split(shown: &elg_reactive::State<bool>) -> Window {
    Window::sized(
        NavigationSplitView::two(
            side("Sidebar"),
            side("Detail"),
            NavigationSplitViewOptions {
                sidebar_visible: Some(elg_ui::IntoProp::into_prop(shown.clone())),
                ..NavigationSplitViewOptions::default()
            },
        )
        .frame(520.0, 160.0),
        520.0,
        160.0,
    )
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

    with_animation(&Animation::linear(1.0), || shown.set(false));
    animated_frame(&mut window);
    set_frame_time(100.5);

    let drawn = clips(&window);
    let commands = window.tree.paint(window.root, 1.0).commands;

    // The sidebar is still drawn, half way out to the left: 120 of its 240 are left of the window.
    let sidebar = commands
        .iter()
        .find_map(|command| match command {
            Command::Rect(rect) if rect.rect.width == 240.0 => Some(rect.rect),
            _ => None,
        })
        .expect("the sidebar is still drawn");

    assert!(near(sidebar.x, -120.0), "{sidebar:?}");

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

    with_animation(&Animation::linear(1.0), || shown.set(true));
    animated_frame(&mut window);
    set_frame_time(100.5);

    let commands = window.tree.paint(window.root, 1.0).commands;
    let sidebar = commands.iter().find_map(|command| match command {
        Command::Rect(rect) if rect.rect.width == 240.0 => Some(rect.rect),
        Command::Clip(clip) => clip.children.iter().find_map(|child| match child {
            Command::Rect(rect) if rect.rect.width == 240.0 => Some(rect.rect),
            _ => None,
        }),
        _ => None,
    });

    // It is half way in from the left, and the detail is half way to where it goes.
    assert!(near(sidebar.expect("the sidebar is drawn").x, -120.0));

    let detail = clips(&window).last().unwrap().rect;

    assert!(detail.x > 100.0 && detail.x < 241.0, "{detail:?}");

    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    animated_frame(&mut window);

    let settled = clips(&window);

    assert_eq!(settled.len(), 2);
    assert!(near(settled[0].rect.x, 0.0) && near(settled[1].rect.x, 241.0));

    set_frame_time(0.0);
}

#[test]
fn a_sidebar_that_was_dragged_and_is_shown_again_has_its_ideal_width() {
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
        near(clips(&window)[0].rect.width, 240.0),
        "{:?}",
        clips(&window)[0].rect
    );
}
