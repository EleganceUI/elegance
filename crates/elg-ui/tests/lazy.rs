//! The lazy stacks: which rows are made as the scroll view moves, the sizes that are estimated and then
//! known, the lines between rows, and keeping what shows where it is.

mod common;

use common::{Window, square};
use elg_animation::{Animation, Transition, set_frame_time, with_animation};
use elg_geometry::{Edges, Point, ProposedSize, Rect};
use elg_paint::{ShapeStyle, UnitPoint};
use elg_platform::Key;
use elg_reactive::{Scope, State, batch, computed, effect};
use elg_render::display::{Command, RectCommand};
use elg_ui::{
    ForEach, LayoutExt, LazyHStack, LazyVStack, Placement, ScrollAlignment, ScrollPosition,
    ScrollView, Separator, View,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn rects(window: &Window) -> Vec<RectCommand> {
    fn collect(commands: &[Command], into: &mut Vec<RectCommand>) {
        for command in commands {
            match command {
                Command::Rect(rect) => into.push(rect.clone()),
                Command::Scroll(scroll) => collect(&scroll.children, into),
                _ => {}
            }
        }
    }

    let mut all = Vec::new();

    collect(&window.tree.paint(window.root, 1.0).commands, &mut all);

    all
}

fn refresh(window: &mut Window) {
    window.frame();
    window.relayout();
}

/// A list of `count` rows of 20 by 20, which counts how many views were made.
fn rows(count: i32, made: &Rc<Cell<u32>>) -> ForEach {
    let items: Vec<i32> = (0..count).collect();
    let made = made.clone();

    ForEach::new(
        items,
        |item| *item,
        move |_| {
            made.set(made.get() + 1);

            square().frame(20.0, 20.0)
        },
    )
}

#[test]
fn outside_a_scroll_view_every_row_is_made_and_the_size_is_the_sum() {
    let made = Rc::new(Cell::new(0));
    let window = Window::fill(LazyVStack::new(rows(5, &made)).spacing(0.0));

    assert_eq!(made.get(), 5);
    assert_eq!(window.tree.frame(window.root).unwrap().height, 100.0);
}

#[test]
fn in_a_scroll_view_only_the_rows_in_sight_and_half_a_view_each_way_are_made() {
    let made = Rc::new(Cell::new(0));
    let _window = Window::sized(
        ScrollView::new(LazyVStack::new(rows(1000, &made)).spacing(0.0)),
        20.0,
        100.0,
    );

    // From -50 to 150, with the row that starts at 150: rows 0 to 7 of 20 points.
    assert_eq!(made.get(), 8);
}

#[test]
fn a_scroll_view_made_taller_makes_the_rows_that_now_show_though_its_width_is_the_same() {
    let made = Rc::new(Cell::new(0));
    let window = Window::sized(
        ScrollView::new(LazyVStack::new(rows(1000, &made)).spacing(0.0)),
        20.0,
        100.0,
    );

    assert_eq!(made.get(), 8);

    // Only the height changes, as when the bottom edge of a window is dragged down: what the scroll view
    // proposes to its content (the width, and no height) is what it was.
    let taller = ProposedSize {
        width: Some(20.0),
        height: Some(400.0),
    };

    window
        .tree
        .place_settled(window.root, Point::default(), taller);

    // From -200 to 600, half a view each way: rows 0 to 30 of 20 points.
    assert!(
        made.get() >= 31,
        "{} rows are made for a view of 400 points",
        made.get()
    );

    // And a view made shorter again, and taller again, has them.
    let shorter = ProposedSize {
        width: Some(20.0),
        height: Some(60.0),
    };

    window
        .tree
        .place_settled(window.root, Point::default(), shorter);
    window
        .tree
        .place_settled(window.root, Point::default(), taller);

    let drawn = rects(&window)
        .iter()
        .filter(|rect| near(rect.rect.width, 20.0))
        .count();

    assert!(
        drawn >= 20,
        "{drawn} rows are drawn for a view of 400 points"
    );
}

#[test]
fn rows_are_made_as_the_view_scrolls_and_the_rows_left_behind_end() {
    let made = Rc::new(Cell::new(0));
    let mut window = Window::sized(
        ScrollView::new(LazyVStack::new(rows(1000, &made)).spacing(0.0)),
        20.0,
        100.0,
    );
    let drawn = |window: &Window| {
        rects(window)
            .iter()
            .filter(|rect| near(rect.rect.width, 20.0))
            .count()
    };

    assert_eq!(drawn(&window), 8);

    let mut event = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, 1000.0);

    event.precise = true;
    window.events.scroll(event);
    refresh(&mut window);

    // Rows around 1000, the first ones ended.
    assert!(made.get() > 8 && made.get() < 20, "{}", made.get());
    assert!(drawn(&window) <= 12, "{}", drawn(&window));

    let first = rects(&window)
        .into_iter()
        .filter(|rect| near(rect.rect.width, 20.0))
        .map(|rect| rect.rect.y)
        .fold(f32::MAX, f32::min);

    // The first is one of the half view before what shows.
    assert!((900.0..=945.0).contains(&first), "{first}");
}

#[test]
fn what_is_not_made_is_estimated_by_the_average_of_the_sizes_seen() {
    let made = Rc::new(Cell::new(0));
    let window = Window::sized(
        ScrollView::new(LazyVStack::new(rows(1000, &made)).spacing(10.0)),
        20.0,
        100.0,
    );

    // 1000 rows of 20 and 999 spaces of 10, from the rows seen being all 20.
    let height = window
        .tree
        .size_that_fits(
            window.tree.children(window.root)[0],
            elg_geometry::ProposedSize::default(),
        )
        .height;

    assert!(near(height, 20.0 * 1000.0 + 10.0 * 999.0), "{height}");
}

#[test]
fn a_list_of_rows_of_different_heights_converges_to_the_sum_of_what_is_seen() {
    let items: Vec<i32> = (0..50).collect();
    let mut window = Window::sized(
        ScrollView::new(
            LazyVStack::new(ForEach::new(
                items,
                |item| *item,
                |item| square().frame(20.0, 10.0 + (*item % 3) as f32 * 10.0),
            ))
            .spacing(0.0),
        ),
        20.0,
        100.0,
    );

    // Nothing is estimated for what was seen: the content is as tall as the first rows, plus the rest
    // at their average.
    let content = |window: &Window| {
        window
            .tree
            .size_that_fits(
                window.tree.children(window.root)[0],
                elg_geometry::ProposedSize::default(),
            )
            .height
    };

    refresh(&mut window);

    let estimated = content(&window);

    assert!(estimated > 500.0 && estimated < 1500.0, "{estimated}");
}

#[test]
fn rows_of_a_list_with_a_repeated_key_each_have_a_view_and_the_later_are_made_again() {
    let items = State::new(vec![1, 1, 2]);
    let made = Rc::new(Cell::new(0));
    let counted = made.clone();
    let mut window = Window::sized(
        LazyVStack::new(ForEach::new(
            items,
            |item| *item,
            move |_| {
                counted.set(counted.get() + 1);

                square().frame(20.0, 20.0)
            },
        ))
        .spacing(0.0),
        20.0,
        100.0,
    );

    assert_eq!(made.get(), 3);

    let hit = |window: &Window, y: f32| window.path_at(10.0, y).last().copied();
    let (first, second) = (hit(&window, 5.0), hit(&window, 25.0));

    assert!(first.is_some() && second.is_some() && first != second);

    // Nothing is made again with the same items.
    refresh(&mut window);
    assert_eq!(made.get(), 3);
    assert_eq!(hit(&window, 25.0), second);

    // One more item: the repeated one is made again, and the new one.
    items.set(vec![1, 1, 2, 3]);
    refresh(&mut window);

    assert_eq!(made.get(), 5);
    assert_eq!(hit(&window, 5.0), first, "the first with the key was kept");
}

#[test]
fn lines_are_drawn_in_the_middle_of_the_space_after_each_row_but_the_last() {
    let made = Rc::new(Cell::new(0));
    let window = Window::sized(
        LazyVStack::new(rows(3, &made))
            .spacing(10.0)
            .separators(Separator::horizontal().padding_edges(Edges::LEADING, 4.0)),
        100.0,
        200.0,
    );
    let lines: Vec<Rect> = rects(&window)
        .into_iter()
        .map(|rect| rect.rect)
        .filter(|rect| near(rect.height, 1.0))
        .collect();

    assert_eq!(lines.len(), 2, "between the rows and not after the last");
    assert!(near(lines[0].x, 4.0));
    assert!(near(
        lines[0].width,
        window.tree.frame(window.root).unwrap().width - 4.0
    ));
    assert!(near(lines[0].y, 24.5));
}

#[test]
fn any_view_is_between_the_rows_and_is_drawn_for_those_that_are_made() {
    let made = Rc::new(Cell::new(0));
    let window = Window::sized(
        ScrollView::new(
            LazyVStack::new(rows(100, &made))
                .spacing(10.0)
                .separators(square().frame(8.0, 4.0)),
        ),
        40.0,
        100.0,
    );
    let dots: Vec<Rect> = rects(&window)
        .into_iter()
        .map(|rect| rect.rect)
        .filter(|rect| near(rect.height, 4.0))
        .collect();

    assert_eq!(dots.len() as u32, made.get(), "{dots:?}");
    assert_eq!(dots[0], Rect::new(16.0, 23.0, 8.0, 4.0));
    assert_eq!(dots[1], Rect::new(16.0, 53.0, 8.0, 4.0));
}

#[test]
fn a_horizontal_stack_lays_out_along_the_row_and_places_each_across_by_its_alignment() {
    let made = Rc::new(Cell::new(0));
    let window = Window::sized(
        LazyHStack::new(rows(3, &made))
            .spacing(5.0)
            .alignment(elg_geometry::VerticalAlignment::Top),
        200.0,
        100.0,
    );
    let squares: Vec<Rect> = rects(&window).into_iter().map(|rect| rect.rect).collect();

    assert_eq!(squares.len(), 3);
    assert!(near(squares[1].x, 25.0) && near(squares[2].x, 50.0));
    assert!(near(squares[0].y, 0.0));
}

#[test]
fn the_view_scrolls_to_the_row_with_a_key_even_when_it_is_not_made() {
    let position = ScrollPosition::new();
    let made = Rc::new(Cell::new(0));
    let mut window = Window::sized(
        ScrollView::new(LazyVStack::new(rows(1000, &made)).spacing(0.0)).position(position.clone()),
        20.0,
        100.0,
    );

    position.scroll_to(500);

    for _ in 0..8 {
        refresh(&mut window);
    }

    let offset = match &window.tree.paint(window.root, 1.0).commands[0] {
        Command::Scroll(scroll) => scroll.offset.y,
        other => panic!("{other:?}"),
    };

    assert!(near(offset, 10_000.0), "{offset}");
    assert!(near(position.offset().y, 10_000.0));

    // A key that is not in the list does nothing.
    position.scroll_to(5000);
    refresh(&mut window);
    set_frame_time(0.0);
}

#[test]
fn a_view_that_scrolls_a_long_way_keeps_what_shows_where_it_is_as_estimates_become_sizes() {
    // Rows of 40 where the estimate before any is seen is 44: when the sizes are seen, what is above
    // what shows is smaller, and the view moves with it so that the same row shows.
    let top = Rc::new(Cell::new(-1));
    let items: Vec<i32> = (0..400).collect();
    let seen = top.clone();
    let mut window = Window::sized(
        ScrollView::new(
            LazyVStack::new(ForEach::new(
                items,
                |item| *item,
                move |item| {
                    let (seen, item) = (seen.clone(), *item);

                    square()
                        .frame(60.0, 40.0)
                        .on_click_for_test(move || seen.set(item))
                },
            ))
            .spacing(0.0),
        ),
        60.0,
        100.0,
    );

    let mut event = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, 4400.0);

    event.precise = true;
    window.events.scroll(event);
    refresh(&mut window);
    refresh(&mut window);

    let row_at_top = |window: &mut Window| {
        top.set(-1);
        window.click(10.0, 5.0);

        top.get()
    };

    let before = row_at_top(&mut window);

    assert!(before > 0, "{before}");

    for _ in 0..6 {
        refresh(&mut window);
    }

    assert_eq!(row_at_top(&mut window), before);
}

/// What shows: the width that tells each row apart, and where it is on the screen.
fn on_screen(window: &Window) -> Vec<(i32, f32)> {
    let offset = match &window.tree.paint(window.root, 1.0).commands[0] {
        Command::Scroll(scroll) => scroll.offset.y,
        other => panic!("{other:?}"),
    };

    rects(window)
        .iter()
        .map(|rect| (rect.rect.width as i32, rect.rect.y - offset))
        .filter(|(_, y)| *y > -40.0 && *y < 100.0)
        .collect()
}

/// A list of 600 rows of 47 that is scrolled down by `by` at once, so that most of the rows above were never seen. Then
/// `above` of the rows right above what shows become `size` high, and `new` rows are put in near the start. Where the
/// first row that shows is on the screen, before and after.
fn moved_by_rows_above(by: f32, above: i32, size: f32, new: i32) -> (f32, f32) {
    let items = State::new((1..=600).collect::<Vec<i32>>());
    let changed = State::new(0..0);
    let rows = ForEach::new(
        items,
        |row| *row,
        move |row| {
            let row = *row;
            let height = computed(move || match changed.get().contains(&row) {
                true => size,
                false => 47.0,
            });

            // Rows are told apart by their width.
            square().frame(row as f32, height)
        },
    );
    let mut window = Window::sized(
        ScrollView::new(LazyVStack::new(rows).spacing(0.0)),
        600.0,
        600.0,
    );
    let mut scroll = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, by);

    scroll.precise = true;
    refresh(&mut window);
    window.events.scroll(scroll);
    refresh(&mut window);
    refresh(&mut window);

    // It may be cut off at the top.
    let (first, before) = on_screen(&window)[0];

    batch(|| {
        changed.set(first - above..first);
        items.set((1..=20).chain(1001..1001 + new).chain(21..=600).collect());
    });
    refresh(&mut window);

    let (_, after) = on_screen(&window)
        .into_iter()
        .find(|(row, _)| *row == first)
        .unwrap_or((first, f32::NAN));

    (before, after)
}

#[test]
fn what_shows_stays_where_it_is_as_rows_above_it_change_size() {
    // In the middle of the list and at its end, by less than half a view and by several.
    for by in [4700.0, 21150.0, 30000.0] {
        for above in [1, 2, 4, 6] {
            for size in [110.0, 900.0, 10.0, 0.0] {
                for new in [0, 3] {
                    let (before, after) = moved_by_rows_above(by, above, size, new);

                    // What is drawn is at whole pixels.
                    assert!(
                        (before - after).abs() <= 0.5,
                        "scrolled by {by}, {above} rows above {size} high and {new} new: {before} -> {after}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_list_that_gets_shorter_below_as_well_shows_its_end_and_lets_go_of_no_row_that_shows() {
    // Rows above what shows that become this high, as the last six rows go.
    for size in [97.0, 47.0, 10.0] {
        let items = State::new((1..=600).collect::<Vec<i32>>());
        let changed = State::new(false);
        let made = Rc::new(RefCell::new(Vec::new()));
        let rows = {
            let made = made.clone();

            ForEach::new(
                items,
                |row| *row,
                move |row| {
                    let row = *row;
                    let height =
                        computed(move || match changed.get() && (586..588).contains(&row) {
                            true => size,
                            false => 47.0,
                        });

                    made.borrow_mut().push(row);

                    // Rows are told apart by their width.
                    square().frame(row as f32, height)
                },
            )
        };
        let mut window = Window::sized(
            ScrollView::new(LazyVStack::new(rows).spacing(0.0)),
            600.0,
            600.0,
        );
        let mut scroll = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, 30000.0);

        scroll.precise = true;
        refresh(&mut window);
        window.events.scroll(scroll);
        refresh(&mut window);
        refresh(&mut window);

        // Row 588 is the first that shows, and those of half a view above it are made.
        assert!(made.borrow().contains(&582));

        made.borrow_mut().clear();
        batch(|| {
            changed.set(true);
            items.set((1..=594).collect());
        });
        refresh(&mut window);

        let again: Vec<i32> = (made.borrow().iter().copied())
            .filter(|row| *row >= 582)
            .collect();
        let offset = match &window.tree.paint(window.root, 1.0).commands[0] {
            Command::Scroll(scroll) => scroll.offset.y,
            other => panic!("{other:?}"),
        };
        let end = rects(&window)
            .iter()
            .find(|rect| rect.rect.width == 594.0)
            .map_or(f32::NAN, |rect| rect.rect.max_y() - offset);

        assert!(
            again.is_empty(),
            "rows of {size}: {again:?} were made again"
        );
        // What is drawn is at whole pixels.
        assert!(
            (end - 600.0).abs() <= 0.5,
            "rows of {size}: the end is at {end}"
        );
    }
}

#[test]
fn the_rows_that_show_stay_on_the_screen_where_they_are_while_estimates_become_sizes() {
    let items: Vec<i32> = (0..400).collect();
    let mut window = Window::sized(
        ScrollView::new(
            LazyVStack::new(ForEach::new(
                items,
                |item| *item,
                |item| square().frame(10.0 + *item as f32 % 40.0, 40.0),
            ))
            .spacing(0.0),
        ),
        60.0,
        100.0,
    );

    let mut event = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, 4400.0);

    event.precise = true;
    window.events.scroll(event);
    refresh(&mut window);
    refresh(&mut window);

    let before = on_screen(&window);

    assert!(!before.is_empty());

    for _ in 0..6 {
        refresh(&mut window);

        let now = on_screen(&window);

        for (width, y) in &now {
            if let Some((_, was)) = before.iter().find(|(other, _)| other == width) {
                assert!(near(*y, *was), "row {width}: {y} where it was {was}");
            }
        }
    }
}

#[test]
fn the_view_scrolls_along_a_row_to_the_item_in_a_horizontal_list() {
    let position = ScrollPosition::new();
    let made = Rc::new(Cell::new(0));
    let mut window = Window::sized(
        ScrollView::new(LazyHStack::new(rows(1000, &made)).spacing(0.0))
            .axes(elg_ui::ScrollAxes::Horizontal)
            .position(position.clone()),
        100.0,
        20.0,
    );

    position.scroll_to(500);

    for _ in 0..8 {
        refresh(&mut window);
    }

    let offset = match &window.tree.paint(window.root, 1.0).commands[0] {
        Command::Scroll(scroll) => scroll.offset,
        other => panic!("{other:?}"),
    };

    assert!(
        near(offset.x, 10_000.0) && near(offset.y, 0.0),
        "{offset:?}"
    );
}

#[test]
fn a_key_that_goes_ends_its_row_and_the_list_after_it_moves_up() {
    let items = State::new(vec![1, 2, 3]);
    let mut window = Window::sized(
        LazyVStack::new(ForEach::new(
            items,
            |item| *item,
            |_| square().frame(20.0, 20.0),
        ))
        .spacing(0.0),
        20.0,
        100.0,
    );

    assert_eq!(rects(&window).len(), 3);

    items.set(vec![1, 3]);
    refresh(&mut window);

    let tops: Vec<f32> = rects(&window).into_iter().map(|rect| rect.rect.y).collect();

    assert_eq!(tops, [0.0, 20.0]);
    let _ = Key::Tab;
}

#[test]
fn the_press_goes_to_the_row_that_is_drawn_there() {
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let items: Vec<i32> = (0..300).collect();
    let mut window = Window::sized(
        ScrollView::new(
            LazyVStack::new(ForEach::new(
                items,
                |item| *item,
                move |item| {
                    let counted = counted.clone();
                    let item = *item;

                    square().frame(60.0, 20.0).on_click_for_test(move || {
                        if item == 52 {
                            counted.set(counted.get() + 1);
                        }
                    })
                },
            ))
            .spacing(0.0),
        ),
        60.0,
        100.0,
    );

    let mut event = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, 1040.0);

    event.precise = true;
    window.events.scroll(event);
    refresh(&mut window);

    // Row 52 is at 1040: the top of the view.
    window.click(10.0, 5.0);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_lazy_vertical_stack_in_a_two_axis_scroll_view_widens_for_newly_materialized_rows() {
    let position = ScrollPosition::new();
    let items: Vec<i32> = (0..40).collect();
    let mut window = Window::sized(
        ScrollView::new(
            LazyVStack::new(ForEach::new(
                items,
                |item| *item,
                |item| {
                    let width = if *item < 20 { 40.0 } else { 220.0 };

                    square().frame(width, 20.0)
                },
            ))
            .spacing(0.0),
        )
        .axes(elg_ui::ScrollAxes::Both)
        .position(position.clone()),
        100.0,
        100.0,
    );

    // Initially only narrow rows (width 40) are materialized, so there is no horizontal scroll.
    position.scroll_to_offset(Point::new(f32::INFINITY, 0.0));
    refresh(&mut window);
    assert_eq!(position.offset().x, 0.0);

    // Scroll down into the wide rows (width 220), then verify horizontal scrolling expands to fit.
    position.scroll_to_offset(Point::new(0.0, 500.0));
    refresh(&mut window);
    position.scroll_to_offset(Point::new(f32::INFINITY, 500.0));
    refresh(&mut window);

    assert!(
        near(position.offset().x, 120.0),
        "expected horizontal scroll to widen to 220 - 100 = 120, got {:?}",
        position.offset()
    );
}

trait ClickForTest {
    fn on_click_for_test(self, action: impl Fn() + 'static) -> elg_ui::View;
}

impl ClickForTest for elg_ui::View {
    fn on_click_for_test(self, action: impl Fn() + 'static) -> elg_ui::View {
        use elg_ui::EventExt;

        self.on_click(move |_| action())
    }
}

/// How far the scroll view that is the content of the window is scrolled, as it is drawn.
fn scrolled(window: &Window) -> Point {
    match &window.tree.paint(window.root, 1.0).commands[0] {
        Command::Scroll(scroll) => scroll.offset,
        other => panic!("{other:?}"),
    }
}

/// Has the window laid out again until rows that are not made yet are.
fn settle(window: &mut Window) {
    for _ in 0..8 {
        refresh(window);
    }
}

#[test]
fn a_row_is_brought_into_sight_with_the_least_scrolling_and_stays_where_it_is_in_sight() {
    let position = ScrollPosition::new();
    let made = Rc::new(Cell::new(0));
    let mut window = Window::sized(
        ScrollView::new(LazyVStack::new(rows(1000, &made)).spacing(0.0)).position(position.clone()),
        20.0,
        100.0,
    );

    // Below what shows: at the end of the view, with the room of 8 that a row gets.
    position.scroll_to_with(500, |o| o.align(ScrollAlignment::Nearest));
    settle(&mut window);

    let end = 501.0 * 20.0 + 8.0 - 100.0;

    assert!(near(scrolled(&window).y, end), "{:?}", scrolled(&window));

    // One that is in sight, and a key that is not in the list.
    for key in [498, 5000] {
        position.scroll_to_with(key, |o| o.align(ScrollAlignment::Nearest));
        settle(&mut window);

        assert!(near(scrolled(&window).y, end), "{key}");
    }

    // Above it: at the start of the view.
    position.scroll_to_with(400, |o| o.align(ScrollAlignment::Nearest));
    settle(&mut window);

    assert!(near(scrolled(&window).y, 400.0 * 20.0 - 8.0));
    assert!(made.get() < 200, "{}", made.get());
}

#[test]
fn a_row_that_is_not_made_yet_goes_to_the_middle_and_the_end_of_the_view() {
    // The estimate is 44, and the rows are 80 high: they move as they are made.
    for (align, start) in [
        (ScrollAlignment::Center, 60.0),
        (ScrollAlignment::End, 120.0),
    ] {
        let position = ScrollPosition::new();
        let mut window = Window::sized(
            ScrollView::new(
                LazyVStack::new(ForEach::new(
                    (0..500).collect::<Vec<i32>>(),
                    |item| *item,
                    |item| square().frame(if *item == 300 { 10.0 } else { 20.0 }, 80.0),
                ))
                .spacing(0.0),
            )
            .position(position.clone()),
            20.0,
            200.0,
        );

        position.scroll_to_with(300, |o| o.align(align));
        settle(&mut window);

        let row = rects(&window)
            .into_iter()
            .find(|rect| rect.rect.width == 10.0)
            .expect("the row is made");
        let top = row.rect.y - scrolled(&window).y;

        assert!(near(top, start), "{align:?} {top}");
    }
}

#[test]
fn a_row_that_is_gone_to_only_where_it_is_hidden_is_followed_as_the_rows_above_it_are_measured() {
    let height = |item: i32| 12.0 + ((item * 37) % 11) as f32 * 31.0;
    let place = |key: i32, if_hidden: bool| {
        let position = ScrollPosition::new();
        let mut window = Window::sized(
            ScrollView::new(
                LazyVStack::new(ForEach::new(
                    (0..500).collect::<Vec<i32>>(),
                    |item| *item,
                    move |item| square().frame(20.0, height(*item)),
                ))
                .spacing(0.0),
            )
            .position(position.clone()),
            20.0,
            400.0,
        );

        settle(&mut window);
        position.scroll_to_with(key, |o| {
            o.align(ScrollAlignment::Center).if_hidden(if_hidden)
        });
        settle(&mut window);

        scrolled(&window).y
    };

    assert!(near(place(15, true), place(15, false)));
    assert_eq!(place(0, true), 0.0);
}

#[test]
fn a_row_that_is_longer_than_was_estimated_is_brought_into_sight_before_the_list_is_built() {
    // The estimate is 44: by that the row would be in sight.
    let position = ScrollPosition::new();

    position.scroll_to_with(3, |o| o.align(ScrollAlignment::Nearest));

    let items: Vec<i32> = (0..100).collect();
    let mut window = Window::sized(
        ScrollView::new(
            LazyVStack::new(ForEach::new(
                items,
                |item| *item,
                |_| square().frame(20.0, 80.0),
            ))
            .spacing(0.0),
        )
        .position(position.clone()),
        20.0,
        200.0,
    );

    settle(&mut window);

    let offset = scrolled(&window).y;

    assert!(near(offset, 4.0 * 80.0 + 8.0 - 200.0), "{offset}");
}

#[test]
fn a_view_that_a_person_scrolls_is_not_taken_back_to_the_row_that_was_asked_for() {
    let asks: [fn(&ScrollPosition); 2] = [
        |position| position.scroll_to(500),
        |position| position.scroll_to_with(500, |o| o.align(ScrollAlignment::Nearest)),
    ];

    for ask in asks {
        let position = ScrollPosition::new();
        let mut window = Window::sized(
            ScrollView::new(LazyVStack::new(rows(1000, &Rc::default())).spacing(0.0))
                .position(position.clone()),
            20.0,
            100.0,
        );

        ask(&position);
        refresh(&mut window);

        let before = position.offset().y;
        let mut event = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, 300.0);

        event.precise = true;
        window.events.scroll(event);
        settle(&mut window);

        let offset = position.offset().y;

        assert!(near(offset, before + 300.0), "{before} {offset}");
    }
}

/// How high row `row` of [`uneven`] is.
fn uneven_height(row: i32) -> f32 {
    match row % 25 {
        10 => 1500.0,
        _ => 20.0 + (row * 37 % 90) as f32,
    }
}

/// A list of 400 rows whose heights no estimate finds, some of them longer than the view. Rows are told apart by their
/// width, which is 20 more than their key.
fn uneven(position: &ScrollPosition) -> Window {
    let rows = ForEach::new(
        (0..400).collect::<Vec<i32>>(),
        |row| *row,
        |row| square().frame(*row as f32 + 20.0, uneven_height(*row)),
    );

    Window::sized(
        ScrollView::new(LazyVStack::new(rows).spacing(0.0)).position(position.clone()),
        420.0,
        600.0,
    )
}

/// The rows that show in a list of [`uneven`], and where the first of them is.
fn uneven_on_screen(window: &Window) -> (Vec<i32>, f32) {
    let offset = scrolled(window).y;
    let showing: Vec<RectCommand> = rects(window)
        .into_iter()
        .filter(|rect| {
            rect.rect.width >= 20.0
                && rect.rect.max_y() - offset > 0.5
                && rect.rect.y - offset < 599.5
        })
        .collect();

    (
        showing
            .iter()
            .map(|rect| rect.rect.width as i32 - 20)
            .collect(),
        showing
            .first()
            .map_or(f32::NAN, |rect| rect.rect.y - offset),
    )
}

#[test]
fn the_view_gets_to_the_row_that_it_is_asked_for_however_wrong_the_estimates_are() {
    let position = ScrollPosition::new();
    let mut window = uneven(&position);
    let mut row = 7;
    let mut missed = Vec::new();

    for _ in 0..60 {
        row = (row * 211 + 97) % 390;
        position.scroll_to(row);

        for _ in 0..24 {
            window.step();
        }

        let (rows, at) = uneven_on_screen(&window);

        if rows.first() != Some(&row) || at.abs() > 0.5 {
            missed.push((row, rows.first().copied(), at));
        }
    }

    assert_eq!(missed, []);
}

#[test]
fn a_view_asked_for_a_row_in_an_animation_glides_there_past_rows_that_are_made() {
    for (from, to) in [(0, 40), (0, 300), (300, 0), (120, 90), (200, 203)] {
        let position = ScrollPosition::new();
        let mut window = uneven(&position);
        let changed = State::new(0);
        let scope = Scope::new();

        // Another change in the same animation has what moves in the layout glide too.
        scope.run(|| {
            effect(move || {
                changed.get();
            })
        });

        window.set_time(0.0);
        position.scroll_to(from);

        for _ in 0..24 {
            window.step();
        }

        with_animation(Animation::linear(1.0), || {
            changed.set(1);
            position.scroll_to(to);
        });

        let start = scrolled(&window).y;
        let mut before = start;

        for frame in 0..=75 {
            window.set_time(f64::from(frame) / 60.0);

            let (rows, _) = uneven_on_screen(&window);
            let offset = scrolled(&window).y;
            let covered: f32 = rects(&window)
                .iter()
                .filter(|rect| rect.rect.width >= 20.0)
                .map(|rect| {
                    (rect.rect.max_y().min(offset + 600.0) - rect.rect.y.max(offset)).max(0.0)
                })
                .sum();

            assert!(
                covered > 599.0,
                "from {from} to {to}: {covered} of 600 in frame {frame}, {rows:?}"
            );
            assert!(
                rows.is_sorted_by(|a, b| a + 1 == *b),
                "from {from} to {to}: {rows:?} in frame {frame}"
            );

            before = offset;
        }

        let (rows, at) = uneven_on_screen(&window);

        assert_eq!(rows.first(), Some(&to), "from {from}");
        assert!(at.abs() <= 0.5, "from {from} to {to}: {at}");
        assert!((before - start).abs() > 1.0);
    }
}

#[test]
fn a_view_that_is_made_again_goes_on_at_the_row_it_was_at() {
    let position = ScrollPosition::new();
    let (rows, at) = {
        let mut window = uneven(&position);

        position.scroll_to(230);

        for _ in 0..24 {
            window.step();
        }

        let mut scroll = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, 33.0);

        scroll.precise = true;
        window.events.scroll(scroll);
        window.step();

        uneven_on_screen(&window)
    };
    let mut window = uneven(&position);

    for _ in 0..24 {
        window.step();
    }

    let (rows_again, at_again) = uneven_on_screen(&window);

    assert_eq!(rows_again, rows);
    // What is drawn is at whole pixels.
    assert!((at_again - at).abs() <= 1.0, "{at} -> {at_again}");

    // Asked to go elsewhere before it is made, it does.
    drop(window);
    position.scroll_to_top();

    let mut window = uneven(&position);

    window.step();
    assert_eq!(scrolled(&window).y, 0.0);
}

#[test]
fn rows_that_show_are_not_seen_to_move_as_rows_are_put_in_above_them_in_an_animation() {
    let items = State::new((0..200).collect::<Vec<i32>>());
    let rows = ForEach::new(
        items,
        |row| *row,
        |row| square().frame(*row as f32 + 20.0, 30.0),
    );
    let position = ScrollPosition::new();
    let mut window = Window::sized(
        ScrollView::new(LazyVStack::new(rows).spacing(0.0)).position(position.clone()),
        420.0,
        300.0,
    );

    window.set_time(0.0);
    position.scroll_to(100);

    for _ in 0..24 {
        window.step();
    }

    let place_of = |window: &Window, row: i32| {
        let offset = scrolled(window).y;

        rects(window)
            .iter()
            .find(|rect| rect.rect.width == row as f32 + 20.0)
            .map(|rect| rect.rect.y - offset)
    };

    assert_eq!(place_of(&window, 100), Some(0.0));

    with_animation(Animation::linear(1.0), || {
        items.update(|items| {
            items.splice(98..98, [300, 301, 302]);
            // Within what shows a row is taken out, and those after it glide up.
            items.retain(|item| *item != 104);
        });
    });

    for (time, below) in [(0.0, 150.0), (0.5, 135.0), (1.0, 120.0)] {
        window.set_time(time);

        assert_eq!(place_of(&window, 100), Some(0.0), "at {time}");
        assert_eq!(place_of(&window, 105), Some(below), "at {time}");
    }
}

/// The squares that are drawn in a scroll view: how wide, how far down in the content, and how opaque.
fn faded(window: &Window) -> Vec<(f32, f32, f32)> {
    fn collect(commands: &[Command], opacity: f32, found: &mut Vec<(f32, f32, f32)>) {
        for command in commands {
            match command {
                Command::Rect(rect) => {
                    let ShapeStyle::Color(color) = rect.fill else {
                        panic!("a plain color");
                    };

                    found.push((rect.rect.width, rect.rect.y, opacity * color.a));
                }
                Command::Layer(layer) => collect(&layer.children, opacity * layer.opacity, found),
                Command::Clip(clip) => collect(&clip.children, opacity, found),
                _ => {}
            }
        }
    }

    let mut found = Vec::new();

    for command in window.tree.paint(window.root, 1.0).commands {
        if let Command::Scroll(scroll) = command {
            collect(&scroll.children, 1.0, &mut found);
        }
    }

    found.sort_by(|a, b| a.0.total_cmp(&b.0));

    found
}

/// A list of squares, each as wide as its number and 20 high.
fn squares(items: State<Vec<i32>>, view: impl Fn(View) -> View + 'static) -> Window {
    let rows = ForEach::new(
        items,
        |row| *row,
        move |row| view(square().frame(*row as f32, 20.0)),
    );

    Window::sized(
        ScrollView::new(LazyVStack::new(rows).spacing(0.0)),
        100.0,
        100.0,
    )
}

#[test]
fn rows_come_and_go_in_an_animation_and_those_after_them_glide() {
    let items = State::new(vec![10, 20, 30]);
    let mut window = squares(items, |view| view);

    window.set_time(0.0);
    with_animation(Animation::linear(1.0), || items.set(vec![10, 30, 40]));
    window.set_time(0.0);
    window.set_time(0.5);
    assert_eq!(
        faded(&window),
        [
            (10.0, 0.0, 1.0),
            (20.0, 20.0, 0.5),
            (30.0, 30.0, 1.0),
            (40.0, 40.0, 0.5)
        ]
    );
    window.set_time(1.0);
    window.step();
    assert_eq!(
        faded(&window),
        [(10.0, 0.0, 1.0), (30.0, 20.0, 1.0), (40.0, 40.0, 1.0)]
    );

    // With no animation, they are there and gone at once.
    items.set(vec![10, 50]);
    window.step();
    assert_eq!(faded(&window), [(10.0, 0.0, 1.0), (50.0, 20.0, 1.0)]);
}

#[test]
fn a_row_goes_with_the_transition_that_it_has() {
    let items = State::new(vec![10, 20]);
    let mut window = squares(items, |view| {
        view.transition(Transition::slide_to(Edges::BOTTOM))
    });

    window.set_time(0.0);
    with_animation(Animation::linear(1.0), || items.set(vec![10]));
    window.set_time(0.0);
    window.set_time(0.5);
    assert_eq!(faded(&window), [(10.0, 0.0, 1.0), (20.0, 30.0, 1.0)]);
    window.set_time(1.0);
    window.step();
    assert_eq!(faded(&window), [(10.0, 0.0, 1.0)]);
}

#[test]
fn a_row_that_is_scrolled_to_does_not_come_in_whenever_its_item_did() {
    let items = State::new(vec![1]);
    let mut window = squares(items, |view| view);

    window.set_time(0.0);
    with_animation(Animation::linear(1.0), || items.set((1..60).collect()));
    window.set_time(0.0);
    window.set_time(0.2);
    // Those that were made come in.
    assert!(faded(&window).iter().any(|(.., opacity)| *opacity < 0.5));
    window.scroll(50.0, 50.0, 0.0, 600.0);
    window.step();

    let offset = scrolled(&window).y;
    let shown: Vec<f32> = faded(&window)
        .into_iter()
        .filter(|(_, y, _)| *y >= offset && *y < offset + 100.0)
        .map(|(.., opacity)| opacity)
        .collect();

    assert_eq!(offset, 600.0);
    assert!(shown.len() >= 5);
    assert!(shown.iter().all(|opacity| *opacity == 1.0), "{shown:?}");
}

#[test]
fn a_view_that_is_made_again_goes_on_deep_inside_a_row_that_is_longer_than_estimated() {
    // The long row is far down in a list of short ones, or is all but the start of a list that is held at its end.
    for (count, long, anchor, by) in [
        (60, 30, UnitPoint::TOP, 1200.0),
        (2, 1, UnitPoint::BOTTOM, -430.0),
    ] {
        let position = ScrollPosition::new();
        let make = || {
            let rows = ForEach::new(
                (0..count).collect::<Vec<i32>>(),
                |row| *row,
                move |row| {
                    let height = if *row == long { 3000.0 } else { 40.0 };

                    square().frame(*row as f32 + 20.0, height)
                },
            );
            let mut window = Window::sized(
                ScrollView::new(LazyVStack::new(rows).spacing(0.0))
                    .anchor(anchor)
                    .position(position.clone()),
                420.0,
                600.0,
            );

            for _ in 0..24 {
                window.step();
            }

            window
        };
        let mut window = make();

        position.scroll_to(long);

        for _ in 0..24 {
            window.step();
        }

        if anchor == UnitPoint::BOTTOM {
            position.scroll_to_end();
            window.step();
        }

        let mut scroll = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, by);

        scroll.precise = true;
        window.events.scroll(scroll);
        window.step();

        let there = uneven_on_screen(&window);

        assert_eq!(there.0, [long]);
        drop(window);
        assert_eq!(uneven_on_screen(&make()), there);
    }
}
