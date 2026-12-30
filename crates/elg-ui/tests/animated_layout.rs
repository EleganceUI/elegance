//! Elements that move or resize when a layout that is animated puts them somewhere else.

mod common;

use common::{Window, square};
use elg_animation::{
    Animation, LayoutAnimationScope, set_frame_time, take_flush_animation, with_animation,
};
use elg_geometry::Rect;
use elg_reactive::State;
use elg_ui::{
    AnimationExt, ContentMode, ElementId, EnvironmentExt, EnvironmentKey, EnvironmentValues,
    ForEach, HStack, IntoView, LayoutExt, Length, Prop, Rectangle, VStack, View,
};

fn list(items: &State<Vec<i32>>) -> Window {
    Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        *items,
        |item| *item,
        |_| square().frame(20.0, 20.0),
    )))
}

/// What the app does for a frame: the effects, then the layout under the animation they ran in.
fn frame(window: &mut Window) {
    window.frame();

    let scope = LayoutAnimationScope::new(take_flush_animation());

    window.relayout();
    drop(scope);

    // The frame's layout is the end of the update that its changes were in.
    elg_reactive::end_update();
}

fn drawn(window: &Window, id: ElementId) -> Rect {
    window.tree.frame(id).unwrap()
}

fn element_at(window: &Window, y: f32) -> ElementId {
    *window.path_at(5.0, y).last().expect("an element is there")
}

#[test]
fn what_is_moved_by_an_animated_layout_glides_to_its_place() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let mut window = list(&items);

    frame(&mut window);

    let second = element_at(&window, 25.0);

    assert_eq!(drawn(&window, second).y, 20.0);

    with_animation(Animation::linear(1.0), || items.set(vec![2, 3]));
    frame(&mut window);

    // It is placed at the top, and drawn where it was until the time comes.
    assert_eq!(window.tree.target_frame(second).unwrap().y, 0.0);
    assert_eq!(drawn(&window, second).y, 20.0);

    set_frame_time(100.5);
    assert!((drawn(&window, second).y - 10.0).abs() < 0.01);

    set_frame_time(101.5);
    assert_eq!(drawn(&window, second).y, 0.0);

    set_frame_time(0.0);
}

#[test]
fn what_it_draws_and_what_is_hit_follow_the_frame_that_moves() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let mut window = list(&items);

    frame(&mut window);

    let second = element_at(&window, 25.0);

    with_animation(Animation::linear(1.0), || items.set(vec![2, 3]));
    frame(&mut window);
    set_frame_time(100.5);

    // Half way up: it is under the point that is at the middle, and not at its place yet.
    assert_eq!(element_at(&window, 15.0), second);

    set_frame_time(0.0);
}

#[test]
fn a_change_of_place_with_no_animation_is_at_once() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let mut window = list(&items);

    frame(&mut window);

    let second = element_at(&window, 25.0);

    items.set(vec![2, 3]);
    frame(&mut window);

    assert_eq!(drawn(&window, second).y, 0.0);

    set_frame_time(0.0);
}

#[test]
fn a_new_layout_while_it_moves_goes_on_from_where_it_is() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3, 4]);
    let mut window = list(&items);

    frame(&mut window);

    let third = element_at(&window, 45.0);

    // 40 to 20, half way by 100.5: at 30.
    with_animation(Animation::linear(1.0), || items.set(vec![2, 3, 4]));
    frame(&mut window);
    set_frame_time(100.5);
    assert!((drawn(&window, third).y - 30.0).abs() < 0.01);

    // Then to 0: it starts from 30 and does not jump.
    with_animation(Animation::linear(1.0), || items.set(vec![3, 4]));
    frame(&mut window);

    assert!((drawn(&window, third).y - 30.0).abs() < 0.01);

    set_frame_time(101.0);
    assert!((drawn(&window, third).y - 15.0).abs() < 0.01);

    set_frame_time(0.0);
}

#[test]
fn a_frame_is_asked_for_while_something_moves_and_not_after() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let mut window = list(&items);

    frame(&mut window);
    assert!(!window.tree.paint(window.root, 1.0).animating);

    with_animation(Animation::linear(1.0), || items.set(vec![2, 3]));
    frame(&mut window);
    set_frame_time(100.5);
    assert!(window.tree.paint(window.root, 1.0).animating);

    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    frame(&mut window);
    assert!(!window.tree.paint(window.root, 1.0).animating);

    set_frame_time(0.0);
}

#[test]
fn what_is_inside_a_view_that_does_not_animate_its_layout_is_placed_at_once() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let mut window = Window::fill(VStack::new().spacing(0.0).child(
        ForEach::new(items, |item| *item, |_| square().frame(20.0, 20.0)).animates_layout(false),
    ));

    frame(&mut window);

    let second = element_at(&window, 25.0);

    with_animation(Animation::linear(1.0), || items.set(vec![2, 3]));
    frame(&mut window);

    assert_eq!(drawn(&window, second).y, 0.0);

    set_frame_time(0.0);
}

#[test]
fn text_whose_content_changes_is_placed_at_once_and_what_is_beside_it_glides() {
    set_frame_time(100.0);

    let content = State::new("ab".to_owned());
    let mut window = Window::fill(
        elg_ui::HStack::new()
            .spacing(0.0)
            .child(elg_ui::Text::new(content))
            .child(square().frame(20.0, 20.0)),
    );

    frame(&mut window);

    let text = window.tree.children(window.root)[0];
    let beside = window.tree.children(window.root)[1];
    let (text_before, beside_before) = (drawn(&window, text), drawn(&window, beside));

    with_animation(Animation::linear(1.0), || {
        content.set("a much longer line".to_owned())
    });
    frame(&mut window);

    // The text is at its place, which is wider; what is beside it has not moved yet.
    assert_ne!(drawn(&window, text).width, text_before.width);
    assert_eq!(
        drawn(&window, text).x,
        window.tree.target_frame(text).unwrap().x
    );
    assert_eq!(drawn(&window, beside), beside_before);
    assert_ne!(window.tree.target_frame(beside).unwrap(), beside_before);

    set_frame_time(0.0);
}

#[test]
fn the_modifier_nearest_what_is_laid_out_says_whether_it_glides() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let mut window = Window::fill(
        VStack::new().spacing(0.0).child(
            ForEach::new(items, |item| *item, |_| square().frame(20.0, 20.0))
                .animates_layout(true)
                .animates_layout(false),
        ),
    );

    frame(&mut window);

    let second = element_at(&window, 25.0);

    with_animation(Animation::linear(1.0), || items.set(vec![2, 3]));
    frame(&mut window);

    // The inner one glides: it is the one that is next to the list.
    assert!(drawn(&window, second).y > 15.0);

    set_frame_time(0.0);
}

#[test]
fn a_change_of_a_watched_value_moves_what_it_moves_with_the_animation_of_the_modifier() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let mut window = Window::fill(
        VStack::new()
            .spacing(0.0)
            .child(ForEach::new(
                items,
                |item| *item,
                |_| square().frame(20.0, 20.0),
            ))
            .animation(Animation::linear(1.0), items),
    );

    frame(&mut window);

    let second = element_at(&window, 25.0);

    // No with_animation around the change: the modifier is what animates it.
    items.set(vec![2, 3]);
    frame(&mut window);

    assert_eq!(window.tree.target_frame(second).unwrap().y, 0.0);
    assert_eq!(drawn(&window, second).y, 20.0);

    set_frame_time(100.5);
    assert!((drawn(&window, second).y - 10.0).abs() < 0.01);

    // A later change that the modifier does not watch snaps.
    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    frame(&mut window);
    assert_eq!(drawn(&window, second).y, 0.0);

    set_frame_time(0.0);
}

#[test]
fn modifiers_around_one_view_each_animate_what_they_watch() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let other = State::new(0);
    let mut window = Window::fill(
        VStack::new()
            .spacing(0.0)
            .child(ForEach::new(
                items,
                |item| *item,
                |_| square().frame(20.0, 20.0),
            ))
            .animation(Animation::linear(1.0), items)
            .animation(Animation::linear(1.0), other),
    );

    frame(&mut window);

    let second = element_at(&window, 25.0);

    // The value of the inner modifier changes, and the outer one watches another.
    items.set(vec![2, 3]);
    frame(&mut window);

    assert_eq!(drawn(&window, second).y, 20.0);

    set_frame_time(0.0);
}

#[test]
fn a_function_of_values_can_be_watched() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let counted = items;
    let mut window = Window::fill(
        VStack::new()
            .spacing(0.0)
            .child(ForEach::new(
                items,
                |item| *item,
                |_| square().frame(20.0, 20.0),
            ))
            .animation(
                Animation::linear(1.0),
                elg_ui::Watch(move || counted.get().len()),
            ),
    );

    frame(&mut window);

    let second = element_at(&window, 25.0);

    items.set(vec![2, 3]);
    frame(&mut window);

    assert_eq!(drawn(&window, second).y, 20.0);

    set_frame_time(0.0);
}

#[test]
fn what_is_leaving_goes_along_with_the_view_around_it_that_moves() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let shown = State::new(false);
    let mut window = Window::fill(
        VStack::new()
            .spacing(0.0)
            .child(elg_ui::If::new(shown, square().frame(20.0, 20.0)))
            .child(VStack::new().spacing(0.0).child(ForEach::new(
                items,
                |item| *item,
                |_| square().frame(20.0, 20.0),
            ))),
    );

    frame(&mut window);

    let second = element_at(&window, 25.0);

    with_animation(Animation::linear(1.0), || {
        shown.set(true);
        // The list is as tall as it was: it only moves.
        items.set(vec![1, 3, 4]);
    });
    frame(&mut window);

    // The list moves down by 20, and the row that goes is still where it was, from 20.
    assert_eq!(drawn(&window, second).y, 20.0);

    set_frame_time(100.5);

    // Half way down with the rest of the list.
    assert!((drawn(&window, second).y - 30.0).abs() < 0.01);

    set_frame_time(0.0);
}

/// Where the squares and rectangles of `view` are before, half way through and after a change in an animation.
fn frames_on_the_way(view: impl Fn(State<bool>) -> View, of: impl Fn(&Window) -> f32) -> [f32; 3] {
    let on = State::new(false);
    let mut window = Window::sized(view(on), 100.0, 100.0);

    set_frame_time(100.0);
    frame(&mut window);

    let before = of(&window);

    with_animation(Animation::linear(1.0), || on.set(true));
    frame(&mut window);
    assert_eq!(of(&window), before, "it starts where it was");
    set_frame_time(100.5);

    let half = of(&window);

    set_frame_time(101.0);

    let after = of(&window);

    // With no animation it is there at once.
    on.set(false);
    frame(&mut window);
    assert_eq!(of(&window), before);
    set_frame_time(0.0);

    [before, half, after]
}

#[test]
fn a_spacing_that_follows_state_is_glided_to() {
    let second = |window: &Window| {
        let children = window.tree.children(window.root);

        drawn(window, children[1])
    };
    let spacing = |on: State<bool>| Prop::from_fn(move || if on.get() { 40.0 } else { 0.0 });
    let two = || [square().frame(20.0, 20.0), square().frame(20.0, 20.0)];

    let down = frames_on_the_way(
        |on| {
            VStack::new()
                .spacing(spacing(on))
                .children(two())
                .into_view()
        },
        |window| second(window).y - drawn(window, window.root).y,
    );
    let across = frames_on_the_way(
        |on| {
            HStack::new()
                .spacing(spacing(on))
                .children(two())
                .into_view()
        },
        |window| second(window).x - drawn(window, window.root).x,
    );

    assert_eq!(down, [20.0, 40.0, 60.0]);
    assert_eq!(across, [20.0, 40.0, 60.0]);
}

#[test]
fn an_aspect_ratio_that_follows_state_is_glided_to() {
    let ratio = |on: State<bool>| Prop::from_fn(move || if on.get() { 5.0 } else { 1.0 });
    let heights = frames_on_the_way(
        |on| Rectangle.aspect_ratio(ratio(on), ContentMode::Fit),
        |window| drawn(window, window.root).height,
    );

    assert_eq!(heights, [100.0, 60.0, 20.0]);
}

struct Gap;

impl EnvironmentKey for Gap {
    type Value = f32;
    const NAME: &'static str = "test.gap";

    fn default_value(_: &EnvironmentValues) -> f32 {
        1.0
    }
}

#[test]
fn a_spacing_and_a_ratio_can_go_by_the_environment_where_they_are_used() {
    let gap = || Prop::from_environment(|environment: &EnvironmentValues| environment.get::<Gap>());
    let size = |gap_set: Option<State<f32>>| {
        let view = VStack::new()
            .spacing(gap())
            .child(square().frame(20.0, 20.0))
            .child(Rectangle.aspect_ratio(gap(), ContentMode::Fit))
            .into_view()
            .frame_with(|o| o.width(Length::Ideal).height(Length::Ideal));
        let view = match gap_set {
            Some(gap) => view.environment::<Gap>(gap),
            None => view,
        };

        Window::fill(view)
    };
    let height = |window: &Window| drawn(window, window.root).height;

    // The rectangle is 10 wide where it is offered nothing.
    assert_eq!(height(&size(None)), 20.0 + 1.0 + 10.0);

    let gap = State::new(4.0);
    let mut window = size(Some(gap));

    assert_eq!(height(&window), 20.0 + 4.0 + 2.5);
    gap.set(5.0);
    frame(&mut window);
    assert_eq!(height(&window), 20.0 + 5.0 + 2.0);
}
