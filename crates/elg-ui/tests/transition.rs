//! What a view does as it comes in or goes out of a view that changes, when the change is animated.

mod common;

use common::{Window, square};
use elg_animation::{Animation, Transition, set_frame_time, with_animation};
use elg_display::Command;
use elg_geometry::Size;
use elg_reactive::State;
use elg_ui::{If, TransitionExt, VStack, ViewExt};

fn layout(window: &mut Window) {
    window.frame();
    window.relayout();
    window.relayout();
}

fn size(window: &Window) -> Size {
    window.tree.frame(window.root).unwrap().size()
}

/// How opaque what is drawn is: a rectangle by its fill, and what is in a layer by the layer.
fn opacities(window: &Window) -> Vec<f32> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .map(|command| match command {
            Command::Layer(layer) => layer.opacity,
            Command::Rect(rect) => match &rect.fill {
                elg_paint::ShapeStyle::Color(color) => color.a,
                _ => 1.0,
            },
            _ => 1.0,
        })
        .collect()
}

fn window(on: &State<bool>) -> Window {
    Window::fill(
        VStack::new()
            .spacing(0.0)
            .child(
                If::new(on.clone(), square().frame(20.0, 20.0))
                    .otherwise(square().frame(30.0, 50.0)),
            )
            .child(square().frame(10.0, 10.0)),
    )
}

#[test]
fn a_change_with_no_animation_swaps_the_views_at_once() {
    let on = State::new(true);
    let mut window = window(&on);
    let count = |window: &Window| window.tree.len();
    let before = count(&window);

    on.set(false);
    layout(&mut window);

    assert_eq!(size(&window).height, 60.0);
    assert!(count(&window) <= before + 1, "the old view is gone");
}

#[test]
fn an_animated_change_keeps_what_goes_on_screen_fading_until_it_is_over_and_the_layout_is_the_new_one()
 {
    set_frame_time(100.0);

    let on = State::new(true);
    let mut window = window(&on);

    with_animation(&Animation::linear(1.0), || on.set(false));
    layout(&mut window);

    // The layout is that of what came: 50 and 10 high; what goes is still drawn, fading out, and
    // what came is fading in.
    assert_eq!(size(&window).height, 60.0);

    set_frame_time(100.5);

    let fading: Vec<f32> = opacities(&window)
        .into_iter()
        .filter(|opacity| *opacity < 1.0)
        .collect();

    assert_eq!(fading.len(), 2, "{fading:?}");
    assert!(
        fading.iter().all(|opacity| (*opacity - 0.5).abs() < 0.05),
        "{fading:?}"
    );

    let during = window.tree.len();

    set_frame_time(102.0);

    // Over: what is painted is no more than what is there, and the layout that follows removes it.
    window.tree.paint(window.root, 1.0);
    layout(&mut window);

    assert!(window.tree.len() < during, "what left is removed");
    assert!(opacities(&window).iter().all(|opacity| *opacity == 1.0));

    set_frame_time(0.0);
}

#[test]
fn a_view_that_is_leaving_takes_no_presses() {
    set_frame_time(100.0);

    let on = State::new(true);
    let clicks = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = clicks.clone();
    let mut window = Window::fill(If::new(
        on.clone(),
        elg_ui::EventExt::on_click(square().frame(50.0, 50.0), move |_| {
            counted.set(counted.get() + 1)
        }),
    ));

    with_animation(&Animation::linear(1.0), || on.set(false));
    layout(&mut window);
    set_frame_time(100.5);
    window.click(10.0, 10.0);

    assert_eq!(clicks.get(), 0);

    set_frame_time(0.0);
}

#[test]
fn the_transition_of_a_view_says_how_it_comes_in() {
    set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(
        VStack::new().child(If::new(
            on.clone(),
            square()
                .frame(40.0, 40.0)
                .transition(Transition::offset(100.0, 0.0)),
        )),
    );

    layout(&mut window);

    with_animation(&Animation::linear(1.0), || on.set(true));
    layout(&mut window);
    set_frame_time(100.5);

    let rect = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .find_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect),
            _ => None,
        })
        .expect("the view is drawn");

    // Half way in from 100 points away.
    assert!(
        (rect.x - 50.0 - window.tree.frame(window.root).unwrap().x).abs() < 3.0,
        "{rect:?}"
    );

    set_frame_time(0.0);
}
