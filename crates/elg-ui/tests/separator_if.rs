//! The separator and the view that is one of two.

mod common;

use common::{Window, square};
use elg_geometry::{Edges, HorizontalAlignment, LayoutDirection, ProposedSize, Rect, Size};
use elg_paint::ShapeStyle;
use elg_reactive::{State, computed};
use elg_render::display::{Command, RectCommand};
use elg_ui::{
    EnvironmentExt, EventExt, ForEach, HStack, If, IntoView, LayoutExt, Length, Placement,
    ScrollView, Separator, Spacer, Text, VStack, View,
};
use std::cell::Cell;
use std::rc::Rc;

fn rects(window: &Window) -> Vec<RectCommand> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect),
            _ => None,
        })
        .collect()
}

#[test]
fn a_horizontal_separator_is_as_wide_as_offered_and_a_point_thick_in_the_outline_colour() {
    let window = Window::sized(Separator::horizontal(), 80.0, 50.0);
    let line = &rects(&window)[0];

    assert_eq!(line.rect, Rect::new(0.0, 0.0, 80.0, 1.0));
    assert!(matches!(line.fill, ShapeStyle::Color(color) if color.r > 0.8));
    assert_eq!(
        window
            .tree
            .size_that_fits(window.root, ProposedSize::default())
            .height,
        1.0
    );
}

#[test]
fn a_vertical_separator_is_as_tall_as_offered_and_the_inset_leaves_both_ends_clear() {
    let window = Window::sized(Separator::vertical().inset(4.0).thickness(2.0), 50.0, 60.0);
    let line = &rects(&window)[0];

    assert_eq!(line.rect, Rect::new(0.0, 4.0, 2.0, 52.0));

    let window = Window::sized(Separator::horizontal().inset(10.0), 80.0, 50.0);

    assert_eq!(rects(&window)[0].rect, Rect::new(10.0, 0.0, 60.0, 1.0));
}

#[test]
fn a_separator_is_as_thick_where_nothing_is_offered_across_it() {
    // As in a stack that scrolls.
    let window = Window::sized(
        Separator::horizontal().frame_with(|o| o.height(Length::Ideal)),
        80.0,
        50.0,
    );

    assert_eq!(rects(&window)[0].rect, Rect::new(0.0, 0.0, 80.0, 1.0));

    let window = Window::sized(
        Separator::vertical()
            .thickness(2.0)
            .frame_with(|o| o.width(Length::Ideal)),
        80.0,
        50.0,
    );

    assert_eq!(rects(&window)[0].rect, Rect::new(0.0, 0.0, 2.0, 50.0));
}

#[test]
fn separators_sit_between_what_a_stack_holds() {
    let window = Window::sized(
        VStack::new()
            .spacing(0.0)
            .child(square().frame(30.0, 10.0))
            .child(Separator::horizontal())
            .child(square().frame(30.0, 10.0)),
        100.0,
        100.0,
    );

    assert_eq!(rects(&window)[1].rect.y, 10.0);
    assert_eq!(window.tree.frame(window.root).unwrap().height, 21.0);

    let across = Window::sized(
        HStack::new()
            .spacing(0.0)
            .child(square().frame(10.0, 30.0))
            .child(Separator::vertical())
            .child(square().frame(10.0, 30.0)),
        100.0,
        100.0,
    );

    // The line is as tall as it is offered, so the stack is.
    assert_eq!(
        across.tree.frame(across.root).unwrap().size(),
        Size::new(21.0, 100.0)
    );
}

#[test]
fn one_of_two_views_is_shown_by_the_condition_and_the_other_is_gone() {
    let on = State::new(true);
    let mut window =
        Window::fill(If::new(on, square().frame(20.0, 20.0)).otherwise(square().frame(50.0, 10.0)));
    let size = |window: &Window| window.tree.frame(window.root).unwrap().size();

    assert_eq!(size(&window), Size::new(20.0, 20.0));
    assert_eq!(rects(&window).len(), 1);

    on.set(false);
    window.frame();
    window.relayout();

    assert_eq!(size(&window), Size::new(50.0, 10.0));
    assert_eq!(rects(&window).len(), 1);

    on.set(true);
    window.frame();
    window.relayout();

    assert_eq!(size(&window), Size::new(20.0, 20.0));
}

#[test]
fn a_branch_that_is_shown_is_a_direct_child_of_a_stack_and_an_empty_one_takes_no_room() {
    let on = State::new(false);
    let mut window = Window::fill(
        VStack::new()
            .spacing(10.0)
            .child(square().frame(20.0, 20.0))
            .child(If::new(on, square().frame(20.0, 20.0)))
            .child(square().frame(20.0, 20.0)),
    );
    let height = |window: &Window| window.tree.frame(window.root).unwrap().height;

    // Two views and the space between them, and nothing for the one that is not there.
    assert_eq!(height(&window), 50.0);

    on.set(true);
    window.frame();
    window.relayout();

    assert_eq!(height(&window), 80.0);
}

#[test]
fn a_spacer_in_a_branch_still_takes_the_room_that_is_left() {
    let window = Window::sized(
        HStack::new()
            .child(square().frame(20.0, 20.0))
            .child(If::new(true, Spacer::new()))
            .child(square().frame(20.0, 20.0)),
        100.0,
        20.0,
    );
    let xs: Vec<f32> = rects(&window).iter().map(|rect| rect.rect.x).collect();

    assert_eq!(xs, vec![0.0, 80.0]);
}

#[test]
fn what_a_branch_made_ends_when_it_goes_and_what_it_holds_is_new_when_it_comes_back() {
    let on = State::new(true);
    let reads = Rc::new(Cell::new(0));
    let runs = Rc::new(Cell::new(0));
    let (counted, ran) = (reads.clone(), runs.clone());
    let inner = State::new("a".to_owned());
    let shown = inner;
    let mut window = Window::fill(
        If::new(
            on,
            elg_ui::View::component(move || {
                ran.set(ran.get() + 1);

                let shown = shown;
                let counted = counted.clone();

                Text::new(elg_ui::Prop::from_fn(move || {
                    counted.set(counted.get() + 1);

                    shown.get()
                }))
                .into_view()
            }),
        )
        .otherwise(square().frame(10.0, 10.0)),
    );

    assert_eq!(runs.get(), 1);

    on.set(false);
    window.frame();

    let before = reads.get();

    inner.set("b".to_owned());
    window.frame();

    assert_eq!(reads.get(), before, "its effects have ended");

    on.set(true);
    window.frame();

    assert_eq!(runs.get(), 2, "built again");
}

#[test]
fn a_view_in_a_branch_that_is_removed_gets_no_more_presses() {
    let on = State::new(true);
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let mut window = Window::fill(If::new(
        on,
        square()
            .frame(30.0, 30.0)
            .on_click(move |_| counted.set(counted.get() + 1)),
    ));

    window.click(10.0, 10.0);
    assert_eq!(clicks.get(), 1);

    on.set(false);
    window.frame();
    window.changed();
    window.click(10.0, 10.0);

    assert_eq!(clicks.get(), 1);
}

/// Where what is drawn and meant is, from the top.
fn bars(window: &Window, is_meant: impl Fn(Rect) -> bool) -> Vec<Rect> {
    rects(window)
        .into_iter()
        .map(|command| command.rect)
        .filter(|rect| is_meant(*rect))
        .collect()
}

#[test]
fn separators_are_in_the_middle_of_each_space_and_take_no_room() {
    let items = State::new(vec![1, 2, 3]);
    let list =
        move || ForEach::new(items, |item| *item, |_| square().frame(20.0, 20.0)).into_view();
    let mut window = Window::fill(
        VStack::new()
            .spacing(10.0)
            .alignment(HorizontalAlignment::Leading)
            .separators(square().frame(6.0, 2.0))
            .child(list())
            .child(square().frame(40.0, 20.0)),
    );
    let lines = |window: &Window| bars(window, |rect| rect.height == 2.0);

    // As without them.
    assert_eq!(
        window.tree.frame(window.root).unwrap().size(),
        Size::new(40.0, 110.0)
    );
    assert_eq!(
        lines(&window),
        [24.0, 54.0, 84.0].map(|y| Rect::new(0.0, y, 6.0, 2.0)),
    );

    // They go with the children.
    items.set(vec![1]);
    window.frame();
    window.relayout();

    assert_eq!(lines(&window), [Rect::new(0.0, 24.0, 6.0, 2.0)]);

    items.set(Vec::new());
    window.frame();
    window.relayout();

    assert!(lines(&window).is_empty(), "there is nothing on both sides");
}

#[test]
fn a_spacer_is_part_of_the_space_that_a_separator_is_in_the_middle_of() {
    for direction in [LayoutDirection::LeftToRight, LayoutDirection::RightToLeft] {
        let window = Window::sized(
            HStack::new()
                .separators(Separator::new())
                .child(square().frame(20.0, 20.0))
                .child(Spacer::new())
                .child(square().frame(20.0, 20.0))
                .layout_direction(direction),
            100.0,
            20.0,
        );

        assert_eq!(
            bars(&window, |rect| rect.width == 1.0),
            [Rect::new(49.5, 0.0, 1.0, 20.0)],
            "{direction:?}"
        );
    }
}

#[test]
fn a_separator_follows_state_and_is_no_button() {
    let wide = State::new(false);
    let presses = Rc::new(Cell::new(0));
    let pressed = presses.clone();
    let mut window = Window::fill(
        VStack::new()
            .spacing(10.0)
            .separators(
                square()
                    .on_click(move |_| pressed.set(pressed.get() + 1))
                    .frame(computed(move || if wide.get() { 20.0 } else { 10.0 }), 4.0),
            )
            .child(square().frame(20.0, 20.0))
            .child(square().frame(20.0, 20.0)),
    );
    let lines = |window: &Window| bars(window, |rect| rect.height == 4.0);

    assert_eq!(lines(&window), [Rect::new(5.0, 23.0, 10.0, 4.0)]);

    wide.set(true);
    window.frame();
    window.relayout();

    assert_eq!(lines(&window), [Rect::new(0.0, 23.0, 20.0, 4.0)]);

    window.click(10.0, 25.0);
    window.click(10.0, 1.0);

    assert_eq!(presses.get(), 0);
}

#[test]
fn separators_are_behind_a_child_that_is_in_front_of_the_others_and_over_the_rest() {
    let row = |width: f32| square().frame(width, 20.0);
    let list = |first: View| {
        VStack::new()
            .spacing(0.0)
            .separators(square().frame(90.0, 2.0))
            .child(first)
            .child(row(20.0))
            .child(row(30.0))
            .child(square().frame(10.0, 200.0))
    };
    let widths = |window: &Window| -> Vec<f32> {
        fn collect(commands: &[Command], into: &mut Vec<f32>) {
            for command in commands {
                match command {
                    Command::Rect(rect) if rect.rect.height >= 2.0 => into.push(rect.rect.width),
                    Command::Scroll(scroll) => collect(&scroll.children, into),
                    _ => {}
                }
            }
        }

        let mut found = Vec::new();

        collect(&window.tree.paint(window.root, 1.0).commands, &mut found);

        found
    };
    let lines = [90.0; 3];
    let rest = [20.0, 30.0, 10.0];

    let window = Window::fill(list(row(40.0)));

    assert_eq!(widths(&window), [&[40.0][..], &rest, &lines].concat());

    let window = Window::fill(list(row(40.0).z_index(1.0)));

    assert_eq!(widths(&window), [&rest[..], &lines, &[40.0]].concat());

    let window = Window::sized(
        ScrollView::new(list(row(40.0).pinned(Edges::TOP))),
        100.0,
        60.0,
    );

    assert_eq!(widths(&window), [&rest[..], &lines, &[40.0]].concat());
}
