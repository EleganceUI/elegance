//! Where floating content goes: the numbers of the C++ tests.

use elg_geometry::{Point, Rect, Size};
use elg_ui::{FloatingAlignment, FloatingEdge, FloatingPlacement, place_floating};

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
