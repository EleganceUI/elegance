//! Grids: the lines of a flowing grid, and the rows and columns of a table. No C++ test pins any of
//! this but the track sizes and one golden scene; the numbers here are worked by hand from the rules
//! of the C++, with the working in the comments.

mod common;

use common::{Window, square};
use elg_geometry::{Alignment, HorizontalAlignment, Rect, Size, VerticalAlignment};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    ForEach, Grid, GridItem, GridRow, HGrid, IntoView, LayoutExt, Placement, VGrid, View,
};

const INFINITY: f32 = f32::INFINITY;

fn boxed(width: f32, height: f32) -> View {
    square().frame(width, height)
}

/// Where the rectangles drawn are, in the order they are drawn.
fn rects(window: &Window) -> Vec<Rect> {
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

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn assert_rects(found: &[Rect], expected: &[(f32, f32, f32, f32)]) {
    assert_eq!(found.len(), expected.len(), "{found:?}");

    for (rect, &(x, y, width, height)) in found.iter().zip(expected) {
        assert!(
            near(rect.x, x)
                && near(rect.y, y)
                && near(rect.width, width)
                && near(rect.height, height),
            "{rect:?} is not ({x}, {y}, {width}, {height}) in {found:?}"
        );
    }
}

fn two_flexible() -> Vec<GridItem> {
    vec![
        GridItem::flexible_between(10.0, INFINITY),
        GridItem::flexible_between(10.0, INFINITY),
    ]
}

fn size_of(window: &Window) -> Size {
    window.tree.frame(window.root).unwrap().size()
}

#[test]
fn two_flexible_columns_share_the_width_and_centre_their_cells_as_in_the_golden_scene() {
    // 200 wide and 8 between the columns: 96 each, at 0 and 104. Boxes of 40 by 20 are centred in
    // them, at 28 and 132, in rows 20 high with the 8 between them.
    let grid = VGrid::new(two_flexible())
        .child(boxed(40.0, 20.0))
        .child(boxed(40.0, 20.0))
        .child(boxed(40.0, 20.0))
        .child(boxed(40.0, 20.0));
    let window = Window::sized(grid, 200.0, 60.0);

    assert_rects(
        &rects(&window),
        &[
            (28.0, 0.0, 40.0, 20.0),
            (132.0, 0.0, 40.0, 20.0),
            (28.0, 28.0, 40.0, 20.0),
            (132.0, 28.0, 40.0, 20.0),
        ],
    );
}

#[test]
fn a_cell_is_offered_all_of_its_place_so_a_flexible_view_fills_it() {
    let grid = VGrid::new(two_flexible()).spacing(0.0).child(square());
    let window = Window::sized(grid, 100.0, 50.0);

    // One cell in the first of two columns; it is as high as the view is ideally (a flexible view
    // asked for no height takes the 10 it is given) and fills its column.
    let found = rects(&window);

    assert_eq!(found.len(), 1);
    assert!(near(found[0].width, 50.0), "{:?}", found[0]);
}

#[test]
fn the_grids_spacing_is_the_gap_between_lines_and_an_items_spacing_the_gap_after_its_track() {
    let items = vec![
        GridItem::fixed(20.0).spacing(4.0),
        GridItem::fixed(20.0).spacing(100.0),
    ];
    let grid = VGrid::new(items)
        .spacing(10.0)
        .alignment(Alignment::TOP_LEADING)
        .child(boxed(20.0, 10.0))
        .child(boxed(20.0, 10.0))
        .child(boxed(20.0, 10.0));
    let window = Window::sized(grid, 200.0, 200.0);

    // The second column starts after the 4 of the first; the second row, after the 10 between lines.
    // The last line is short: one cell, and nothing for the one it lacks.
    assert_rects(
        &rects(&window),
        &[
            (0.0, 0.0, 20.0, 10.0),
            (24.0, 0.0, 20.0, 10.0),
            (0.0, 20.0, 20.0, 10.0),
        ],
    );

    // And the size across is the tracks and the 4 between, along the lines and the 10.
    assert_eq!(size_of(&window), Size::new(44.0, 30.0));
}

#[test]
fn which_alignment_a_cell_has_is_its_own_then_its_tracks_then_the_grids() {
    let items = vec![
        GridItem::fixed(40.0).alignment(Alignment::TRAILING),
        GridItem::fixed(40.0),
    ];
    let grid = VGrid::new(items)
        .spacing(0.0)
        .alignment(Alignment::BOTTOM)
        .child(boxed(10.0, 10.0))
        .child(boxed(10.0, 10.0))
        .child(boxed(10.0, 10.0).grid_cell_alignment(Alignment::TOP_LEADING))
        .child(boxed(10.0, 20.0));
    let window = Window::sized(grid, 80.0, 80.0);

    // Lines of 10 and 20. Row 1: the track's trailing (centred vertically, as its alignment is
    // that of a whole `Alignment`: trailing is centre-vertical in the line of 10), then the grid's
    // bottom. Row 2: its own top leading, then the line's full height.
    let found = rects(&window);

    assert!(near(found[0].x, 30.0), "{:?}", found[0]);
    assert!(near(found[1].x, 40.0 + 15.0), "{:?}", found[1]);
    assert!(
        near(found[2].x, 0.0) && near(found[2].y, 10.0),
        "{:?}",
        found[2]
    );
}

#[test]
fn a_grid_of_only_fixed_tracks_is_as_wide_as_they_are_however_much_room_it_has() {
    let grid = VGrid::new([GridItem::fixed(30.0), GridItem::fixed(20.0)])
        .child(boxed(30.0, 10.0))
        .child(boxed(20.0, 10.0));
    let window = Window::sized(grid, 100.0, 50.0);

    // 30 and 20 and the 8 between, and not the 100 offered.
    assert_eq!(size_of(&window), Size::new(58.0, 10.0));
}

#[test]
fn an_adaptive_item_makes_as_many_columns_as_fit_and_the_children_flow_into_them() {
    // 500 wide, tracks of at least 150 with 10 between: three of (500 - 20) / 3 = 160.
    let grid = VGrid::new([GridItem::adaptive_between(150.0, INFINITY).spacing(10.0)])
        .alignment(Alignment::TOP_LEADING)
        .children((0..4).map(|_| boxed(160.0, 10.0)));
    let window = Window::sized(grid, 500.0, 100.0);

    assert_rects(
        &rects(&window),
        &[
            (0.0, 0.0, 160.0, 10.0),
            (170.0, 0.0, 160.0, 10.0),
            (340.0, 0.0, 160.0, 10.0),
            (0.0, 18.0, 160.0, 10.0),
        ],
    );
}

#[test]
fn the_cells_of_a_for_each_flow_like_the_other_children_and_follow_the_list() {
    let items = State::new(vec![1, 2, 3]);
    let grid = VGrid::new([GridItem::fixed(20.0), GridItem::fixed(20.0)])
        .spacing(0.0)
        .alignment(Alignment::TOP_LEADING)
        .child(ForEach::new(items, |item| *item, |_| boxed(20.0, 10.0)));
    let mut window = Window::sized(grid, 100.0, 100.0);

    assert_rects(
        &rects(&window),
        &[
            (0.0, 0.0, 20.0, 10.0),
            (20.0, 0.0, 20.0, 10.0),
            (0.0, 10.0, 20.0, 10.0),
        ],
    );

    items.set(vec![1, 2, 3, 4]);
    window.frame();
    window.relayout();

    // The list grew by one, and its cell is the second of the second line.
    assert_rects(
        &rects(&window),
        &[
            (0.0, 0.0, 20.0, 10.0),
            (20.0, 0.0, 20.0, 10.0),
            (0.0, 10.0, 20.0, 10.0),
            (20.0, 10.0, 20.0, 10.0),
        ],
    );
}

#[test]
fn a_horizontal_grid_has_rows_for_tracks_and_flows_its_children_down_a_column_at_a_time() {
    let grid = HGrid::new([GridItem::fixed(10.0), GridItem::fixed(10.0)])
        .spacing(2.0)
        .alignment(Alignment::TOP_LEADING)
        .child(boxed(20.0, 10.0))
        .child(boxed(20.0, 10.0))
        .child(boxed(30.0, 10.0));
    let window = Window::sized(grid, 200.0, 100.0);

    // Two rows of 10 with 2 between; the first column is as wide as its widest (20) and the second
    // follows after the 2 that separates columns.
    assert_rects(
        &rects(&window),
        &[
            (0.0, 0.0, 20.0, 10.0),
            (0.0, 12.0, 20.0, 10.0),
            (22.0, 0.0, 30.0, 10.0),
        ],
    );
}

fn row(cells: Vec<View>) -> GridRow {
    GridRow::new().children(cells)
}

#[test]
fn the_columns_of_a_table_are_as_wide_as_their_widest_cell_and_rows_as_tall_as_theirs() {
    let table = Grid::new()
        .alignment(Alignment::TOP_LEADING)
        .child(row(vec![boxed(30.0, 10.0), boxed(50.0, 20.0)]))
        .child(row(vec![boxed(40.0, 30.0), boxed(10.0, 10.0)]));
    let window = Window::sized(table, 300.0, 300.0);

    // Columns of 40 and 50 with 8 between; rows of 20 and 30 with 8 between.
    assert_rects(
        &rects(&window),
        &[
            (0.0, 0.0, 30.0, 10.0),
            (48.0, 0.0, 50.0, 20.0),
            (0.0, 28.0, 40.0, 30.0),
            (48.0, 28.0, 10.0, 10.0),
        ],
    );

    // The table is as wide as its columns and not as the room it was offered.
    assert_eq!(size_of(&window), Size::new(98.0, 58.0));
}

#[test]
fn a_view_that_is_not_in_a_row_is_a_row_across_the_whole_width() {
    let table = Grid::new()
        .alignment(Alignment::TOP_LEADING)
        .horizontal_spacing(0.0)
        .vertical_spacing(0.0)
        .child(row(vec![boxed(30.0, 10.0), boxed(30.0, 10.0)]))
        .child(square())
        .child(row(vec![boxed(10.0, 10.0)]));
    let window = Window::sized(table, 300.0, 300.0);
    let found = rects(&window);

    // The middle one is offered the 60 of the columns, and takes it: a flexible view fills.
    assert_eq!(found.len(), 4);
    assert!(near(found[2].width, 60.0), "{:?}", found[2]);
    assert!(near(found[2].x, 0.0));
    assert!(near(found[3].y, found[2].y + found[2].height), "{found:?}");
}

#[test]
fn a_cell_that_spans_columns_widens_them_by_what_it_lacks_shared_equally() {
    let table = Grid::new()
        .alignment(Alignment::TOP_LEADING)
        .child(row(vec![boxed(10.0, 10.0), boxed(10.0, 10.0)]))
        .child(row(vec![boxed(100.0, 10.0).grid_cell_columns(2)]));
    let window = Window::sized(table, 300.0, 300.0);

    // The columns have 10 and 10 and the 8 between: 28. The cell wants 100: 72 more, 36 each, so the
    // columns are 46 and 46 and the second cell starts at 54.
    let found = rects(&window);

    assert!(near(found[1].x, 54.0), "{found:?}");
    assert!(near(found[2].width, 100.0), "{found:?}");
}

#[test]
fn a_column_takes_the_alignment_of_the_first_view_that_sets_it() {
    let table = Grid::new()
        .alignment(Alignment::TOP_LEADING)
        .child(row(vec![
            boxed(50.0, 10.0),
            boxed(10.0, 10.0).grid_column_alignment(HorizontalAlignment::Trailing),
        ]))
        .child(row(vec![boxed(10.0, 10.0), boxed(30.0, 10.0)]));
    let window = Window::sized(table, 300.0, 300.0);
    let found = rects(&window);

    // The second column is 30 wide and starts at 58: its first view is trailing in it, at 78, and
    // the view under it is trailing too, though it is as wide as the column.
    assert!(near(found[1].x, 58.0 + 20.0), "{found:?}");
    assert!(near(found[3].x, 58.0), "{found:?}");
}

#[test]
fn a_row_aligns_its_cells_in_its_height_and_a_cell_can_align_itself() {
    let table = Grid::new().alignment(Alignment::TOP_LEADING).child(
        GridRow::new()
            .alignment(VerticalAlignment::Bottom)
            .child(boxed(10.0, 30.0))
            .child(boxed(10.0, 10.0))
            .child(boxed(10.0, 10.0).grid_cell_alignment(Alignment::TOP_LEADING)),
    );
    let window = Window::sized(table, 300.0, 300.0);
    let found = rects(&window);

    assert!(near(found[1].y, 20.0), "{found:?}");
    assert!(near(found[2].y, 0.0), "{found:?}");
}

#[test]
fn what_is_offered_beyond_the_columns_goes_to_those_that_can_grow_and_less_makes_all_narrower() {
    let table = |width| {
        Window::sized(
            Grid::new()
                .alignment(Alignment::TOP_LEADING)
                .horizontal_spacing(0.0)
                .child(row(vec![boxed(40.0, 10.0), square()])),
            width,
            50.0,
        )
    };

    // The fixed column stays at 40 and the one that can grow takes the rest of 200.
    let wide = rects(&table(200.0));

    assert!(
        near(wide[0].width, 40.0) && near(wide[1].width, 160.0),
        "{wide:?}"
    );

    // Offered 20, less than the 50 they ideally want (40, and 10 for the view that takes what it is
    // given): both columns are 20 / 50 as wide, which is 16 and 4.
    let narrow = rects(&table(20.0));

    // The box of 40 keeps its size however narrow its column is: where the second column starts and
    // how wide it is are the columns'.
    assert!(
        near(narrow[1].x, 16.0) && near(narrow[1].width, 4.0),
        "{narrow:?}"
    );
}

#[test]
fn cell_values_are_read_through_the_modifiers_around_a_view_in_either_order() {
    let inside = boxed(10.0, 10.0).grid_cell_columns(2).padding(1.0);
    let outside = boxed(10.0, 10.0).padding(1.0).grid_cell_columns(2);
    let measure = |cell: View| {
        let table = Grid::new()
            .alignment(Alignment::TOP_LEADING)
            .child(row(vec![boxed(5.0, 5.0), boxed(5.0, 5.0)]))
            .child(row(vec![cell]));

        size_of(&Window::sized(table, 300.0, 300.0)).width
    };

    // Two columns of 5 and the 8 between make 18 and the cell of 12 fits them: neither widens it.
    // Without the span the 12 would make the first column wider.
    assert!(near(measure(inside), 18.0));
    assert!(near(measure(outside), 18.0));
    assert!(measure(boxed(10.0, 10.0).padding(1.0)) > 18.0);
}

#[test]
fn a_for_each_of_rows_makes_a_row_for_each_item() {
    let items = State::new(vec![1, 2]);
    let table = Grid::new()
        .alignment(Alignment::TOP_LEADING)
        .child(ForEach::new(
            items,
            |item| *item,
            |_| row(vec![boxed(10.0, 10.0), boxed(10.0, 10.0)]).into_view(),
        ));
    let window = Window::sized(table, 300.0, 300.0);

    assert_eq!(rects(&window).len(), 4);
    assert_eq!(size_of(&window), Size::new(28.0, 28.0));
}

#[test]
fn a_cell_inside_a_branch_keeps_what_it_says_to_the_grid() {
    let on = State::new(true);
    let table = Grid::new()
        .alignment(Alignment::TOP_LEADING)
        .child(row(vec![boxed(10.0, 10.0), boxed(10.0, 10.0)]))
        .child(GridRow::new().child(elg_ui::If::new(on, boxed(100.0, 10.0).grid_cell_columns(2))));
    let window = Window::sized(table, 300.0, 300.0);
    let found = rects(&window);

    // The span comes through the branch: the two columns are 46 wide each and the second cell of the
    // first row starts after the first and the 8, as in the test of spans.
    assert!(near(found[1].x, 54.0), "{found:?}");
}

#[test]
fn the_cells_of_a_grid_are_not_rows_and_a_selection_of_it_selects_nothing() {
    use elg_ui::EventExt;

    let chosen = State::new(None::<i32>);
    let items = State::new(vec![1, 2, 3, 4]);
    let grid = VGrid::new([GridItem::fixed(20), GridItem::fixed(20)])
        .spacing(0)
        .alignment(Alignment::TOP_LEADING)
        .child(ForEach::new(items, |item| *item, |_| boxed(20.0, 10.0)))
        .selection(chosen);
    let mut window = Window::sized(grid, 100.0, 100.0);

    // As in the C++, only stacks have rows: the cells keep their own size, with none of the padding
    // and the background of a row, and nothing is selected by a click on one.
    assert_rects(
        &rects(&window),
        &[
            (0.0, 0.0, 20.0, 10.0),
            (20.0, 0.0, 20.0, 10.0),
            (0.0, 10.0, 20.0, 10.0),
            (20.0, 10.0, 20.0, 10.0),
        ],
    );

    window.click(30.0, 15.0);
    window.frame();

    assert_eq!(chosen.peek(), None);
}
