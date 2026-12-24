//! Where floating content goes: the numbers of the C++ tests.

use elg_geometry::{Point, Rect, Size};
use elg_ui::{
    FloatingAlignment, FloatingEdge, FloatingOverflow, FloatingPlacement, FloatingSide,
    place_floating,
};

const AREA: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);
const ANCHOR: Rect = Rect::new(100.0, 100.0, 50.0, 20.0);
const SIZE: Size = Size::new(80.0, 40.0);

fn placed(placement: FloatingPlacement) -> Point {
    place_floating(SIZE, ANCHOR, &placement, AREA)
}

#[test]
fn content_goes_below_the_anchor_by_default_and_by_the_placement_where_it_says() {
    let default = FloatingPlacement::default();

    assert_eq!(placed(default), Point::new(100.0, 120.0));
    assert_eq!(
        placed(FloatingPlacement {
            spacing: 4.0,
            ..default
        }),
        Point::new(100.0, 124.0)
    );
    assert_eq!(
        placed(FloatingPlacement {
            alignment: FloatingAlignment::Center,
            ..default
        }),
        Point::new(85.0, 120.0)
    );
    assert_eq!(
        placed(FloatingPlacement {
            alignment: FloatingAlignment::End,
            ..default
        }),
        Point::new(70.0, 120.0)
    );
    assert_eq!(
        placed(FloatingPlacement {
            edge: FloatingEdge::Top,
            spacing: 4.0,
            ..default
        }),
        Point::new(100.0, 56.0)
    );
    assert_eq!(
        placed(FloatingPlacement {
            edge: FloatingEdge::Trailing,
            ..default
        }),
        Point::new(150.0, 100.0)
    );
    assert_eq!(
        placed(FloatingPlacement {
            edge: FloatingEdge::Leading,
            ..default
        }),
        Point::new(20.0, 100.0)
    );
}

#[test]
fn an_offset_moves_it_and_a_position_puts_it_in_the_anchors_coordinates() {
    let default = FloatingPlacement::default();

    assert_eq!(
        placed(FloatingPlacement {
            offset: Point::new(3.0, 5.0),
            ..default
        }),
        Point::new(103.0, 125.0)
    );
    assert_eq!(
        placed(FloatingPlacement {
            position: Some(Point::new(10.0, -30.0)),
            ..default
        }),
        Point::new(110.0, 70.0)
    );
}

#[test]
fn it_flips_to_the_other_side_when_there_is_no_room_and_stays_inside_the_area() {
    let below = FloatingPlacement {
        spacing: 4.0,
        ..FloatingPlacement::default()
    };

    // Near the bottom: above, with the spacing.
    assert_eq!(
        place_floating(SIZE, Rect::new(100.0, 270.0, 50.0, 20.0), &below, AREA),
        Point::new(100.0, 226.0)
    );

    // Near the right: moved to the other end of the anchor.
    assert_eq!(
        place_floating(
            SIZE,
            Rect::new(340.0, 100.0, 50.0, 20.0),
            &FloatingPlacement::default(),
            AREA
        ),
        Point::new(310.0, 120.0)
    );

    // In the corner, with no room either way: kept inside.
    assert_eq!(
        place_floating(
            SIZE,
            Rect::new(390.0, 290.0, 0.0, 0.0),
            &FloatingPlacement::default(),
            AREA
        ),
        Point::new(310.0, 250.0)
    );

    // Wider than the area: at its start.
    assert_eq!(
        place_floating(
            Size::new(500.0, 40.0),
            ANCHOR,
            &FloatingPlacement::default(),
            AREA
        ),
        Point::new(0.0, 120.0)
    );
}

#[test]
fn what_is_open_keeps_its_side_and_stops_at_the_edge_as_its_anchor_moves() {
    let mut side = FloatingSide::default();
    let mut below = |x: f32, y: f32| {
        side.place(
            SIZE,
            Rect::new(x, y, 50.0, 20.0),
            &FloatingPlacement::default(),
            AREA,
        )
    };

    assert_eq!(below(100.0, 200.0), Point::new(100.0, 220.0));

    // To the bottom, where there is room above, and past it.
    assert_eq!(below(100.0, 235.0), Point::new(100.0, 255.0));
    assert_eq!(below(100.0, 245.0), Point::new(100.0, 260.0));
    assert_eq!(below(100.0, 400.0), Point::new(100.0, 260.0));

    // To the right, where there is room from the other end of the anchor.
    assert_eq!(below(330.0, 100.0), Point::new(320.0, 120.0));

    // Back, it goes along again.
    assert_eq!(below(100.0, 200.0), Point::new(100.0, 220.0));

    // One that opened above and from the other end stays there where there is room for the side it wants.
    let mut side = FloatingSide::default();
    let mut above = |x: f32, y: f32| {
        side.place(
            SIZE,
            Rect::new(x, y, 50.0, 20.0),
            &FloatingPlacement::default(),
            AREA,
        )
    };

    assert_eq!(above(340.0, 270.0), Point::new(310.0, 230.0));
    assert_eq!(above(100.0, 100.0), Point::new(70.0, 60.0));
    assert_eq!(above(10.0, 10.0), Point::new(0.0, 0.0));
}

#[test]
fn what_grows_while_it_is_open_keeps_its_side_and_grows_away_from_the_edge() {
    let mut side = FloatingSide::default();
    let mut high = |height: f32| {
        side.place(
            Size::new(80.0, height),
            Rect::new(100.0, 200.0, 50.0, 20.0),
            &FloatingPlacement::default(),
            AREA,
        )
    };

    // Nothing of it is there yet, so no side is chosen for it.
    assert_eq!(high(0.0), Point::new(100.0, 220.0));
    assert_eq!(high(120.0), Point::new(100.0, 80.0));

    let mut side = FloatingSide::default();
    let mut high = |height: f32| {
        side.place(
            Size::new(80.0, height),
            Rect::new(100.0, 200.0, 50.0, 20.0),
            &FloatingPlacement::default(),
            AREA,
        )
    };

    assert_eq!(high(40.0), Point::new(100.0, 220.0));
    assert_eq!(high(120.0), Point::new(100.0, 180.0));
    assert_eq!(high(40.0), Point::new(100.0, 220.0));
}

#[test]
fn what_is_open_goes_by_a_new_spacing_on_the_side_that_it_has() {
    let mut side = FloatingSide::default();
    let mut place = |y: f32, spacing: f32| {
        side.place(
            Size::new(80.0, 40.0),
            Rect::new(100.0, y, 50.0, 20.0),
            &FloatingPlacement::default().spacing(spacing),
            AREA,
        )
    };

    // There is only room above it.
    assert_eq!(place(270.0, 4.0), Point::new(100.0, 226.0));
    assert_eq!(place(200.0, 10.0), Point::new(100.0, 150.0));
}

#[test]
fn what_may_flip_goes_to_the_other_side_when_there_is_only_room_there() {
    let mut side = FloatingSide::default();
    let mut place = |y: f32, height: f32| {
        side.place(
            Size::new(80.0, height),
            Rect::new(100.0, y, 50.0, 20.0),
            &FloatingPlacement::default().overflow(FloatingOverflow::Flip),
            AREA,
        )
    };

    // As it grows, and it stays there as it gets smaller.
    assert_eq!(place(200.0, 40.0), Point::new(100.0, 220.0));
    assert_eq!(place(200.0, 120.0), Point::new(100.0, 80.0));
    assert_eq!(place(200.0, 40.0), Point::new(100.0, 160.0));

    // As the anchor moves.
    assert_eq!(place(30.0, 40.0), Point::new(100.0, 50.0));
}

#[test]
fn what_is_not_a_number_does_not_panic() {
    let nan = f32::NAN;
    let _ = place_floating(
        Size::new(nan, nan),
        Rect::new(nan, 0.0, 1.0, 1.0),
        &FloatingPlacement::default(),
        AREA,
    );
    let _ = place_floating(
        SIZE,
        ANCHOR,
        &FloatingPlacement::default(),
        Rect::new(0.0, 0.0, nan, nan),
    );
}
