//! Elements that move or resize when a layout that is animated puts them somewhere else.

mod common;

use common::{Window, square};
use elg_animation::{
    Animation, LayoutAnimationScope, set_frame_time, take_flush_animation, with_animation,
};
use elg_geometry::Rect;
use elg_reactive::State;
use elg_ui::{ElementId, ForEach, ImplicitAnimationExt, LayoutAnimationExt, VStack, ViewExt};

fn list(items: &State<Vec<i32>>) -> Window {
    Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        items.clone(),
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

    with_animation(&Animation::linear(1.0), || items.set(vec![2, 3]));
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

    with_animation(&Animation::linear(1.0), || items.set(vec![2, 3]));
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
    with_animation(&Animation::linear(1.0), || items.set(vec![2, 3, 4]));
    frame(&mut window);
    set_frame_time(100.5);
    assert!((drawn(&window, third).y - 30.0).abs() < 0.01);

    // Then to 0: it starts from 30 and does not jump.
    with_animation(&Animation::linear(1.0), || items.set(vec![3, 4]));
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

    with_animation(&Animation::linear(1.0), || items.set(vec![2, 3]));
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
    let mut window = Window::fill(
        VStack::new().spacing(0.0).child(
            ForEach::new(items.clone(), |item| *item, |_| square().frame(20.0, 20.0))
                .animates_layout(false),
        ),
    );

    frame(&mut window);

    let second = element_at(&window, 25.0);

    with_animation(&Animation::linear(1.0), || items.set(vec![2, 3]));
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
            .child(elg_ui::Text::new(content.clone()))
            .child(square().frame(20.0, 20.0)),
    );

    frame(&mut window);

    let text = window.tree.children(window.root)[0];
    let beside = window.tree.children(window.root)[1];
    let (text_before, beside_before) = (drawn(&window, text), drawn(&window, beside));

    with_animation(&Animation::linear(1.0), || {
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
            ForEach::new(items.clone(), |item| *item, |_| square().frame(20.0, 20.0))
                .animates_layout(true)
                .animates_layout(false),
        ),
    );

    frame(&mut window);

    let second = element_at(&window, 25.0);

    with_animation(&Animation::linear(1.0), || items.set(vec![2, 3]));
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
                items.clone(),
                |item| *item,
                |_| square().frame(20.0, 20.0),
            ))
            .animation(Animation::linear(1.0), items.clone()),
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
                items.clone(),
                |item| *item,
                |_| square().frame(20.0, 20.0),
            ))
            .animation(Animation::linear(1.0), items.clone())
            .animation(Animation::linear(1.0), other.clone()),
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
    let counted = items.clone();
    let mut window = Window::fill(
        VStack::new()
            .spacing(0.0)
            .child(ForEach::new(
                items.clone(),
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
            .child(elg_ui::If::new(shown.clone(), square().frame(20.0, 20.0)))
            .child(VStack::new().spacing(0.0).child(ForEach::new(
                items.clone(),
                |item| *item,
                |_| square().frame(20.0, 20.0),
            ))),
    );

    frame(&mut window);

    let second = element_at(&window, 25.0);

    with_animation(&Animation::linear(1.0), || {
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
