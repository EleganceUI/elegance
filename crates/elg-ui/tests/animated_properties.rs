//! What a change inside `with_animation`, or inside an implicit `.animation`, does to the
//! properties that views are bound to: opacity, offset and the like glide to the new value over
//! the time of the animation, and a view that is made inside the animation starts at its value.

mod common;

use common::Window;
use elg_animation::{
    Animation, LayoutAnimationScope, set_frame_time, take_flush_animation, with_animation,
};
use elg_geometry::{BorderWidth, Edges, Point};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    AnimationExt, IntoView, LayoutExt, Placement, Progress, Prop, Rectangle, ShapeExt, StyleExt,
    Svg, TextExt, View, Watch,
};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// What the app does for a frame: the effects, then the layout under the animation they ran in.
fn frame(window: &mut Window) {
    window.frame();

    let scope = LayoutAnimationScope::new(take_flush_animation());

    window.relayout();
    drop(scope);

    elg_reactive::end_update();
}

/// The rectangle that is drawn: its alpha, and where its left edge is; and whether the frame says
/// that the window has to be drawn again.
fn drawn(window: &Window) -> (f32, f32, bool) {
    let painted = window.tree.paint(window.root, 1.0);
    let rect = painted
        .commands
        .iter()
        .find_map(|command| match command {
            Command::Rect(rect) => Some(rect.clone()),
            _ => None,
        })
        .expect("a rectangle is drawn");
    let ShapeStyle::Color(color) = rect.fill else {
        panic!("a plain colour");
    };

    (color.a, rect.rect.x, painted.animating)
}

fn square() -> elg_ui::View {
    Rectangle
        .fill(Color::new(0.8, 0.4, 0.2, 1.0))
        .frame(40.0, 20.0)
}

#[test]
fn an_opacity_that_changes_in_an_animation_glides_and_the_window_is_drawn_until_it_arrives() {
    set_frame_time(100.0);

    let opacity = State::new(1.0_f32);
    let mut window = Window::fill(square().opacity(Prop::from_fn(move || opacity.get())));

    frame(&mut window);

    assert_eq!(drawn(&window), (1.0, 0.0, false));

    with_animation(Animation::linear(1.0), || opacity.set(0.2));
    frame(&mut window);

    let (alpha, _, animating) = drawn(&window);

    assert!(near(alpha, 1.0) && animating, "{alpha} {animating}");

    set_frame_time(100.5);

    let (alpha, _, animating) = drawn(&window);

    assert!(near(alpha, 0.6) && animating, "{alpha} {animating}");

    set_frame_time(101.0);

    let (alpha, _, animating) = drawn(&window);

    assert!(near(alpha, 0.2) && !animating, "{alpha} {animating}");

    set_frame_time(0.0);
}

#[test]
fn an_opacity_that_changes_with_no_animation_jumps() {
    set_frame_time(100.0);

    let opacity = State::new(1.0_f32);
    let mut window = Window::fill(square().opacity(Prop::from_fn(move || opacity.get())));

    frame(&mut window);
    opacity.set(0.2);
    frame(&mut window);

    let (alpha, _, animating) = drawn(&window);

    assert!(near(alpha, 0.2) && !animating, "{alpha} {animating}");

    set_frame_time(0.0);
}

#[test]
fn an_offset_glides_in_an_animation() {
    set_frame_time(100.0);

    let x = State::new(0.0_f32);
    let mut window = Window::fill(square().offset(Prop::from_fn(move || x.get()), 0.0));

    frame(&mut window);
    with_animation(Animation::linear(1.0), || x.set(30.0));
    frame(&mut window);
    set_frame_time(100.5);

    let (_, at, animating) = drawn(&window);

    assert!(near(at, 15.0) && animating, "{at} {animating}");

    set_frame_time(101.0);

    let (_, at, animating) = drawn(&window);

    assert!(near(at, 30.0) && !animating, "{at} {animating}");

    set_frame_time(0.0);
}

#[test]
fn an_implicit_animation_glides_what_the_watched_value_changes_in_the_view_inside() {
    set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(
        square()
            .opacity(Prop::from_fn(move || if on.get() { 0.2 } else { 1.0 }))
            .animation(Animation::linear(1.0), Watch(move || on.get())),
    );

    frame(&mut window);
    on.set(true);
    frame(&mut window);
    set_frame_time(100.5);

    let (alpha, _, animating) = drawn(&window);

    assert!(near(alpha, 0.6) && animating, "{alpha} {animating}");

    set_frame_time(0.0);
}

#[test]
fn an_implicit_animation_does_not_reach_a_property_of_what_is_outside_the_view_it_is_on() {
    set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(
        square()
            .animation(Animation::linear(1.0), Watch(move || on.get()))
            .opacity(Prop::from_fn(move || if on.get() { 0.2 } else { 1.0 })),
    );

    frame(&mut window);
    on.set(true);
    frame(&mut window);
    set_frame_time(100.5);

    let (alpha, _, animating) = drawn(&window);

    assert!(near(alpha, 0.2) && !animating, "{alpha} {animating}");

    set_frame_time(0.0);
}

#[test]
fn a_view_made_inside_an_animation_starts_at_its_value() {
    set_frame_time(100.0);

    let opacity = State::new(0.2_f32);
    let mut window = with_animation(Animation::linear(1.0), || {
        Window::fill(square().opacity(Prop::from_fn(move || opacity.get())))
    });

    frame(&mut window);

    let (alpha, _, animating) = drawn(&window);

    assert!(near(alpha, 0.2) && !animating, "{alpha} {animating}");

    set_frame_time(0.0);
}

#[test]
fn a_view_that_an_animated_change_adds_starts_at_its_value_and_does_not_glide_to_it() {
    set_frame_time(100.0);

    let shown = State::new(false);
    let mut window = Window::fill(elg_ui::If::new(
        shown,
        square()
            .opacity(Prop::from_fn(move || if shown.get() { 0.2 } else { 1.0 }))
            .transition(elg_animation::Transition::identity()),
    ));

    frame(&mut window);
    with_animation(Animation::linear(1.0), || shown.set(true));
    frame(&mut window);
    set_frame_time(100.5);

    let painted = window.tree.paint(window.root, 1.0);
    let alpha = painted.commands.iter().find_map(|command| match command {
        Command::Rect(rect) => match &rect.fill {
            ShapeStyle::Color(color) => Some(color.a),
            _ => None,
        },
        _ => None,
    });

    assert!(alpha.is_some_and(|alpha| near(alpha, 0.2)), "{alpha:?}");

    set_frame_time(0.0);
}

/// The rectangle that is drawn, as the display list says, and the layer it is in if there is one.
fn drawn_commands(window: &Window) -> Vec<Command> {
    window.tree.paint(window.root, 1.0).commands
}

#[test]
fn a_scale_glides_in_an_animation() {
    set_frame_time(100.0);

    let scale = State::new(1.0_f32);
    let mut window = Window::fill(square().scale_effect(Prop::from_fn(move || scale.get())));

    frame(&mut window);
    with_animation(Animation::linear(1.0), || scale.set(2.0));
    frame(&mut window);
    set_frame_time(100.5);

    let width = drawn_commands(&window)
        .iter()
        .find_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect.width),
            _ => None,
        });

    // 40 wide at 1, 80 at 2: 60 half way, about the middle.
    assert!(width.is_some_and(|width| near(width, 60.0)), "{width:?}");

    set_frame_time(0.0);
}

#[test]
fn a_blur_glides_in_an_animation() {
    set_frame_time(100.0);

    let radius = State::new(0.0_f32);
    let mut window = Window::fill(square().blur(Prop::from_fn(move || radius.get())));

    frame(&mut window);
    with_animation(Animation::linear(1.0), || radius.set(10.0));
    frame(&mut window);
    set_frame_time(100.5);

    let blur = drawn_commands(&window)
        .iter()
        .find_map(|command| match command {
            Command::Layer(layer) => Some(layer.blur),
            _ => None,
        });

    assert!(blur.is_some_and(|blur| near(blur, 5.0)), "{blur:?}");
    assert!(window.tree.paint(window.root, 1.0).animating);

    set_frame_time(0.0);
}

#[test]
fn a_fill_that_changes_in_an_animation_glides_in_colour() {
    set_frame_time(100.0);

    let red = State::new(true);
    let mut window = Window::fill(
        Rectangle
            .fill(Prop::from_fn(move || {
                ShapeStyle::Color(if red.get() {
                    Color::new(1.0, 0.0, 0.0, 1.0)
                } else {
                    Color::new(0.0, 0.0, 1.0, 1.0)
                })
            }))
            .frame(40.0, 20.0),
    );

    frame(&mut window);
    with_animation(Animation::linear(1.0), || red.set(false));
    frame(&mut window);
    set_frame_time(100.5);

    let fill = drawn_commands(&window)
        .iter()
        .find_map(|command| match command {
            Command::Rect(rect) => Some(rect.fill.clone()),
            _ => None,
        });
    let Some(ShapeStyle::Color(color)) = fill else {
        panic!("a colour: {fill:?}");
    };

    assert!(near(color.r, 0.5) && near(color.b, 0.5), "{color:?}");
    assert!(window.tree.paint(window.root, 1.0).animating);

    set_frame_time(101.0);

    assert!(!window.tree.paint(window.root, 1.0).animating);

    set_frame_time(0.0);
}

#[test]
fn the_fraction_of_a_progress_bar_glides_in_an_animation() {
    set_frame_time(100.0);

    let fraction = State::new(0.0_f32);
    let mut window = Window::sized(
        elg_ui::Progress::new(Prop::from_fn(move || fraction.get())),
        100.0,
        20.0,
    );

    frame(&mut window);
    with_animation(Animation::linear(1.0), || fraction.set(1.0));
    frame(&mut window);
    set_frame_time(100.5);

    let widths: Vec<f32> = drawn_commands(&window)
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect.width),
            _ => None,
        })
        .collect();

    assert!(widths.iter().any(|width| near(*width, 50.0)), "{widths:?}");
    assert!(window.tree.paint(window.root, 1.0).animating);

    set_frame_time(0.0);
}

#[test]
fn a_progress_bar_that_becomes_determinate_in_an_animation_starts_at_its_value() {
    set_frame_time(100.0);

    let fraction = State::new(None::<f32>);
    let mut window = Window::sized(
        elg_ui::Progress::optional(Prop::from_fn(move || fraction.get())),
        100.0,
        20.0,
    );

    frame(&mut window);
    with_animation(Animation::linear(1.0), || fraction.set(Some(0.8)));
    frame(&mut window);
    set_frame_time(100.5);

    let widths: Vec<f32> = drawn_commands(&window)
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect.width),
            _ => None,
        })
        .collect();

    // The bar is 60 wide when it is not asked for more, and filled to four fifths of it.
    assert!(widths.iter().any(|width| near(*width, 48.0)), "{widths:?}");

    set_frame_time(0.0);
}

#[test]
fn the_colour_of_a_text_glides_in_an_animation() {
    set_frame_time(100.0);

    let dark = State::new(true);
    let mut window = Window::fill(elg_ui::Text::new("a").foreground_style(Prop::from_fn(
        move || {
            if dark.get() {
                Color::new(0.0, 0.0, 0.0, 1.0)
            } else {
                Color::new(1.0, 1.0, 1.0, 1.0)
            }
        },
    )));

    frame(&mut window);
    with_animation(Animation::linear(1.0), || dark.set(false));
    frame(&mut window);
    set_frame_time(100.5);

    let color = drawn_commands(&window)
        .iter()
        .find_map(|command| match command {
            Command::Glyphs(run) => run.solid_color(),
            _ => None,
        });

    assert!(color.is_some_and(|color| near(color.r, 0.5)), "{color:?}");
    assert!(window.tree.paint(window.root, 1.0).animating);

    set_frame_time(0.0);
}

#[test]
fn the_value_of_a_slider_that_changes_in_an_animation_glides() {
    set_frame_time(100.0);

    let value = State::new(0.0_f32);
    let mut window = Window::sized(elg_ui::Slider::new(value), 200.0, 30.0);

    frame(&mut window);
    with_animation(Animation::linear(1.0), || value.set(1.0));
    frame(&mut window);
    set_frame_time(100.5);

    let widths: Vec<f32> = drawn_commands(&window)
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect.width),
            _ => None,
        })
        .collect();

    // The track is 180 wide, and the part that is filled is half of it half way.
    assert!(widths.iter().any(|width| near(*width, 90.0)), "{widths:?}");

    set_frame_time(0.0);
}

/// What `view` draws before, half way through and after a change in an animation, which says that the window has to be
/// drawn again until it is over.
fn draws_on_the_way(view: impl Fn(State<bool>) -> View) -> [Vec<Command>; 3] {
    set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(view(on));

    frame(&mut window);

    let before = drawn_commands(&window);

    with_animation(Animation::linear(1.0), || on.set(true));
    frame(&mut window);
    assert_eq!(drawn_commands(&window), before, "it starts where it was");
    set_frame_time(100.5);

    let painted = window.tree.paint(window.root, 1.0);

    assert!(painted.animating);
    set_frame_time(101.0);

    let over = window.tree.paint(window.root, 1.0);

    assert!(!over.animating);
    set_frame_time(0.0);

    [before, painted.commands, over.commands]
}

#[test]
fn corners_that_change_in_an_animation_glide() {
    let radii = draws_on_the_way(|on| {
        square().corner_radius(Prop::from_fn(move || if on.get() { 10.0 } else { 2.0 }))
    })
    .map(|commands| match &commands[0] {
        Command::Clip(clip) => clip.radii,
        other => panic!("clipped, not {other:?}"),
    });

    assert_eq!(radii.map(|radii| radii.top_left), [2.0, 6.0, 10.0]);
    assert_eq!(radii.map(|radii| radii.bottom_right), [2.0, 6.0, 10.0]);
}

#[test]
fn corners_that_glide_are_hit_where_they_are_by_now() {
    set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(
        square().corner_radius(Prop::from_fn(move || if on.get() { 10.0 } else { 0.0 })),
    );
    let hits = |window: &Window| {
        !window
            .tree
            .hit_test(window.root, Point::new(1.0, 1.0))
            .is_empty()
    };

    frame(&mut window);
    drawn_commands(&window);
    assert!(hits(&window));

    with_animation(Animation::linear(1.0), || on.set(true));
    frame(&mut window);
    drawn_commands(&window);
    assert!(hits(&window));

    // The pointer moves before it is drawn again.
    set_frame_time(100.9);
    assert!(!hits(&window));
    set_frame_time(0.0);
}

#[test]
fn a_border_that_becomes_a_hairline_on_the_way_to_a_width_is_not_drawn_on() {
    set_frame_time(100.0);

    let width = State::new(BorderWidth::Points(1.0));
    let mut window =
        Window::fill(square().border_with(Color::BLACK, width, |o| o.edges(Edges::BOTTOM)));

    frame(&mut window);
    with_animation(Animation::linear(1.0), || {
        width.set(BorderWidth::Points(9.0));
    });
    frame(&mut window);
    set_frame_time(100.5);
    assert!(window.tree.paint(window.root, 1.0).animating);

    width.set(BorderWidth::Hairline);
    frame(&mut window);
    assert!(!window.tree.paint(window.root, 1.0).animating);
    set_frame_time(0.0);
}

#[test]
fn a_border_on_one_edge_glides_to_its_width() {
    let heights = draws_on_the_way(|on| {
        let width = Prop::from_fn(move || if on.get() { 9.0 } else { 1.0 });

        square().border_with(Color::BLACK, width, |o| o.edges(Edges::BOTTOM))
    })
    .map(|commands| match commands.last() {
        Some(Command::Rect(rect)) => rect.rect.height,
        other => panic!("a line, not {other:?}"),
    });

    assert_eq!(heights, [1.0, 5.0, 9.0]);
}

/// The red of what is drawn that has the color `of`, which goes from 0 to 1.
fn reds(drawn: [Vec<Command>; 3], of: impl Fn(&Command) -> Option<ShapeStyle>) -> [f32; 3] {
    drawn.map(
        |commands| match commands.iter().filter_map(&of).next_back() {
            Some(ShapeStyle::Color(color)) => color.r,
            other => panic!("a plain color, not {other:?}"),
        },
    )
}

fn red_in(on: State<bool>) -> Prop<Color> {
    Prop::from_fn(move || Color::new(if on.get() { 1.0 } else { 0.0 }, 0.0, 0.0, 1.0))
}

#[test]
fn the_tint_of_a_progress_bar_glides() {
    let drawn = draws_on_the_way(|on| {
        Progress::new(0.5)
            .into_view()
            .frame(100.0, 6.0)
            .tint(red_in(on))
    });
    let [before, half, after] = reds(drawn, |command| match command {
        Command::Rect(rect) => Some(rect.fill.clone()),
        _ => None,
    });

    assert!(near(before, 0.0) && near(after, 1.0) && half > 0.2 && half < 0.8);
}

#[test]
fn the_color_of_a_vector_image_glides() {
    let drawn = draws_on_the_way(|on| {
        Svg::parse(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="currentColor"/></svg>"#,
        )
        .into_view()
        .foreground_style(red_in(on))
    });
    let [before, half, after] = reds(drawn, |command| match command {
        Command::Path(path) => Some(path.fill.clone()),
        Command::Rect(rect) => Some(rect.fill.clone()),
        _ => None,
    });

    assert!(near(before, 0.0) && near(after, 1.0) && half > 0.2 && half < 0.8);
}
