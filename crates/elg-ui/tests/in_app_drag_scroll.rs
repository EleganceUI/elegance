//! An in-app drag scrolls the view that it is held at the edge of, and goes on though the row that it began in is
//! scrolled away.

mod common;

use common::Window;
use elg_geometry::{Alignment, Point};
use elg_paint::Color;
use elg_reactive::State;
use elg_ui::{
    DragOutcome, EventExt, ForEach, HStack, IntoView, LayoutExt, LazyVStack, Rectangle, ScrollAxes,
    ScrollEvent, ScrollPosition, ScrollSnapBehavior, ScrollView, ShapeExt, VStack, View, ZStack,
    window_layer,
};
use std::cell::RefCell;
use std::rc::Rc;

const BLUE: Color = Color::new(0.1, 0.4, 0.9, 1.0);
const FRAME: f64 = 1.0 / 60.0;

type Outcomes = Rc<RefCell<Vec<DragOutcome>>>;
/// What was dropped on which row.
type Drops = Rc<RefCell<Vec<(i32, i32)>>>;

fn layered(view: impl IntoView, width: f32, height: f32) -> Window {
    let mut window = Window::sized(
        window_layer(
            ZStack::new()
                .alignment(Alignment::TOP_LEADING)
                .child(Rectangle.fill(Color::WHITE))
                .child(view),
        ),
        width,
        height,
    );

    frames(&mut window, 2);

    window
}

fn frames(window: &mut Window, count: usize) {
    for _ in 0..count {
        window.advance(FRAME);
    }
}

fn press(window: &mut Window, from: (f32, f32), to: (f32, f32)) {
    window.move_to(from.0, from.1);
    window.down(from.0, from.1);
    window.move_to(to.0, to.1);
}

/// A view of 100 by 200 with a row of 20 for each item, of which one can be dropped on another.
fn list(
    items: State<Vec<i32>>,
    position: &ScrollPosition,
    drops: &Drops,
    outcomes: &Outcomes,
) -> View {
    let (drops, outcomes) = (drops.clone(), outcomes.clone());
    let rows = ForEach::new(
        items,
        |item| *item,
        move |item| {
            let (item, drops, outcomes) = (*item, drops.clone(), outcomes.clone());

            Rectangle
                .fill(BLUE)
                .frame(100.0, 20.0)
                .draggable_with(item, move |options| {
                    options.on_end(move |outcome| outcomes.borrow_mut().push(outcome))
                })
                .drop_destination(move |from: i32, _| {
                    drops.borrow_mut().push((from, item));

                    true
                })
        },
    );

    ScrollView::new(LazyVStack::new(rows).spacing(0.0))
        .position(position.clone())
        .frame(100.0, 200.0)
        .into_view()
}

/// The same, scrolled down by 1000 points, with the row at y 50 on its way to `to`.
fn dragged(to: (f32, f32)) -> (Window, State<Vec<i32>>, ScrollPosition, Drops, Outcomes) {
    let items = State::new((0..100).collect::<Vec<i32>>());
    let (position, drops, outcomes) =
        (ScrollPosition::new(), Drops::default(), Outcomes::default());
    let mut window = layered(list(items, &position, &drops, &outcomes), 200.0, 300.0);

    position.scroll_to_offset(Point::new(0.0, 1000.0), false);
    frames(&mut window, 3);
    press(&mut window, (50.0, 50.0), to);

    (window, items, position, drops, outcomes)
}

/// How far the list goes in half a second with the drag there.
fn goes(to: (f32, f32)) -> f32 {
    let (mut window, _, position, ..) = dragged(to);

    frames(&mut window, 31);

    position.offset().y - 1000.0
}

#[test]
fn a_view_scrolls_while_a_drag_is_at_its_edge_and_faster_the_nearer_it_is() {
    assert_eq!(goes((50.0, 100.0)), 0.0);
    assert_eq!(goes((50.0, 155.0)), 0.0);

    let (near, nearer) = (goes((50.0, 170.0)), goes((50.0, 190.0)));

    assert!(near > 50.0 && nearer > near * 2.0, "{near} {nearer}");
    assert!(goes((50.0, 10.0)) < -200.0);

    // Beside the view it stays.
    assert_eq!(goes((150.0, 190.0)), 0.0);
}

#[test]
fn a_view_goes_on_past_its_edge_and_stops_when_the_drag_comes_back() {
    let (mut window, _, position, _, outcomes) = dragged((50.0, 190.0));

    frames(&mut window, 10);
    window.move_to(50.0, 240.0);

    let before = position.offset().y;

    frames(&mut window, 10);

    let there = position.offset().y;

    assert!(there > before + 50.0, "{before} {there}");

    window.move_to(50.0, 100.0);

    let there = position.offset().y;

    frames(&mut window, 10);
    assert_eq!(position.offset().y, there);

    // And when it ends at the edge.
    window.move_to(50.0, 190.0);
    frames(&mut window, 10);
    window.up(50.0, 190.0);

    let there = position.offset().y;

    frames(&mut window, 10);
    assert_eq!(position.offset().y, there);
    assert_eq!(*outcomes.borrow(), [DragOutcome::Dropped]);
}

#[test]
fn the_view_that_a_drag_came_from_scrolls_past_its_edge_unless_the_drag_can_be_dropped_there() {
    // It never was at the edge on its way there.
    assert!(goes((50.0, 280.0)) > 200.0);

    for takes in [false, true] {
        let position = ScrollPosition::new();
        let rows = Rectangle.fill(BLUE).frame(100.0, 1000.0).draggable(1_u32);
        let below = Rectangle.fill(BLUE).frame(100.0, 100.0);
        let below = if takes {
            below.drop_destination(|_: u32, _| true).into_view()
        } else {
            below.into_view()
        };
        let both = VStack::new()
            .spacing(0.0)
            .child(tall(rows.into_view(), &position))
            .child(below);
        let mut window = layered(both, 100.0, 200.0);

        press(&mut window, (50.0, 50.0), (50.0, 150.0));
        frames(&mut window, 10);

        assert_eq!(position.offset().y > 0.0, !takes);
    }
}

#[test]
fn a_drag_goes_on_when_its_row_is_scrolled_away_and_drops_on_what_came_under_it() {
    let (mut window, _, position, drops, outcomes) = dragged((50.0, 195.0));

    // To the end, which is several views away.
    frames(&mut window, 300);
    assert_eq!(position.offset().y, 1800.0);
    assert!(outcomes.borrow().is_empty());

    window.up(50.0, 195.0);
    frames(&mut window, 1);

    assert_eq!(*drops.borrow(), [(52, 99)]);
    assert_eq!(*outcomes.borrow(), [DragOutcome::Dropped]);
}

#[test]
fn a_drag_goes_on_when_the_wheel_scrolls_its_row_away() {
    let (mut window, _, _, drops, outcomes) = dragged((50.0, 100.0));
    let mut wheel = ScrollEvent::new(Point::new(50.0, 100.0), 0.0, -1000.0);

    wheel.precise = true;
    window.events.scroll(wheel);
    frames(&mut window, 3);
    window.up(50.0, 105.0);

    assert_eq!(*drops.borrow(), [(52, 5)]);
    assert_eq!(*outcomes.borrow(), [DragOutcome::Dropped]);
}

#[test]
fn a_drag_ends_when_its_item_is_taken_out_of_the_list_though_it_is_scrolled_away() {
    let (mut window, items, _, drops, outcomes) = dragged((50.0, 195.0));

    frames(&mut window, 120);
    assert!(outcomes.borrow().is_empty());

    items.update(|items| items.retain(|item| *item != 52));
    frames(&mut window, 2);

    assert_eq!(*outcomes.borrow(), [DragOutcome::Cancelled]);

    window.up(50.0, 195.0);
    assert!(drops.borrow().is_empty());
}

/// A view of 100 by 100 on 1000 points of content.
fn tall(content: View, position: &ScrollPosition) -> View {
    ScrollView::new(content)
        .position(position.clone())
        .frame(100.0, 100.0)
        .into_view()
}

#[test]
fn only_a_view_that_takes_what_is_dragged_scrolls() {
    let positions: [ScrollPosition; 4] = std::array::from_fn(|_| ScrollPosition::new());
    let bare = || Rectangle.fill(BLUE).frame(100.0, 1000.0);
    let source = Rectangle.fill(BLUE).frame(100.0, 100.0).draggable(1_u32);
    let views = HStack::new()
        .spacing(0.0)
        .child(source)
        // Nothing can be dropped, something else can, it can in the view, and it can on all of the view.
        .child(tall(bare().into_view(), &positions[0]))
        .child(tall(
            bare().drop_destination(|_: String, _| true).into_view(),
            &positions[1],
        ))
        .child(tall(
            bare().drop_destination(|_: u32, _| true).into_view(),
            &positions[2],
        ))
        .child(tall(bare().into_view(), &positions[3]).drop_destination(|_: u32, _| true));
    let mut window = layered(views, 500.0, 100.0);

    press(&mut window, (50.0, 50.0), (60.0, 50.0));

    for index in 0..4 {
        window.move_to(150.0 + 100.0 * index as f32, 95.0);
        frames(&mut window, 10);
    }

    let went = positions.map(|position| position.offset().y > 0.0);

    assert_eq!(went, [false, false, true, true]);
}

#[test]
fn the_view_around_goes_on_where_the_one_inside_is_at_its_end() {
    let (inner, outer) = (ScrollPosition::new(), ScrollPosition::new());
    let rows = Rectangle.fill(BLUE).frame(100.0, 150.0).draggable(1_u32);
    let content = VStack::new()
        .spacing(0.0)
        .child(tall(rows.into_view(), &inner))
        .child(Rectangle.fill(BLUE).frame(100.0, 900.0));
    let mut window = layered(tall(content.into_view(), &outer), 100.0, 100.0);

    press(&mut window, (50.0, 50.0), (50.0, 95.0));
    frames(&mut window, 3);
    assert!(inner.offset().y > 0.0);
    assert_eq!(outer.offset().y, 0.0);

    frames(&mut window, 20);
    assert_eq!(inner.offset().y, 50.0);
    assert!(outer.offset().y > 0.0);
}

#[test]
fn a_view_that_snaps_comes_to_rest_in_its_place_after_a_drag() {
    let position = ScrollPosition::new();
    let pages = Rectangle.fill(BLUE).frame(1000.0, 100.0).draggable(1_u32);
    let view = ScrollView::new(pages)
        .axes(ScrollAxes::Horizontal)
        .snap_behavior(ScrollSnapBehavior::Paging)
        .position(position.clone())
        .frame(100.0, 100.0);
    let mut window = layered(view, 100.0, 100.0);

    press(&mut window, (50.0, 50.0), (98.0, 50.0));
    frames(&mut window, 20);

    let there = position.offset().x;

    assert!(there > 100.0 && there % 100.0 != 0.0, "{there}");

    window.up(98.0, 50.0);
    frames(&mut window, 120);

    let there = position.offset().x;

    assert!(there > 0.0 && there % 100.0 == 0.0, "{there}");
}
