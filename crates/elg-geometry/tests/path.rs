//! Path behaviour through the public API.

use elg_geometry::{FillRule, LineCap, LineJoin, Path, Point, Rect, StrokeStyle};

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

fn near(a: f32, b: f32, margin: f32) -> bool {
    (a - b).abs() <= margin
}

fn style(width: f32) -> StrokeStyle {
    StrokeStyle {
        width,
        ..StrokeStyle::default()
    }
}

#[test]
fn rects_and_circles() {
    let mut rect = Path::new();
    rect.add_rect(Rect::new(10.0, 20.0, 30.0, 40.0));
    assert!(rect.contains(p(25.0, 40.0), FillRule::NonZero));
    assert!(!rect.contains(p(5.0, 40.0), FillRule::NonZero));
    let bounds = rect.bounds();
    assert!(near(bounds.x, 10.0, 1e-4) && near(bounds.max_y(), 60.0, 1e-4));

    let mut circle = Path::new();
    circle.add_circle(p(0.0, 0.0), 10.0);
    assert!(circle.contains(p(0.0, 0.0), FillRule::NonZero));
    assert!(circle.contains(p(9.0, 0.0), FillRule::NonZero));
    assert!(
        !circle.contains(p(8.0, 8.0), FillRule::NonZero),
        "outside the circle, inside its box"
    );
    assert!(near(circle.bounds().width, 20.0, 0.1));
}

#[test]
fn fill_rules_decide_overlaps() {
    let mut rings = Path::new();
    rings
        .add_rect(Rect::new(0.0, 0.0, 100.0, 100.0))
        .add_rect(Rect::new(25.0, 25.0, 50.0, 50.0));
    assert!(rings.contains(p(50.0, 50.0), FillRule::NonZero));
    assert!(!rings.contains(p(50.0, 50.0), FillRule::EvenOdd));
    assert!(rings.contains(p(10.0, 10.0), FillRule::EvenOdd));
}

#[test]
fn svg_path_data() {
    let triangle = Path::svg("M10 10 L20 10 L20 20 Z").unwrap();
    assert!(triangle.contains(p(18.0, 12.0), FillRule::NonZero));
    assert!(!triangle.contains(p(12.0, 18.0), FillRule::NonZero));

    // Relative commands, implicit lines after a move, H/V.
    assert_eq!(
        Path::svg("m10 10 10 0 v10 h-10 z").unwrap(),
        Path::svg("M10 10 L20 10 L20 20 L10 20 Z").unwrap()
    );

    // A half circle of radius 5 above the x axis, with packed arc flags.
    let arc = Path::svg("M0 0A5 5 0 0110 0").unwrap().bounds();
    assert!(near(arc.width, 10.0, 0.05) && near(arc.height, 5.0, 0.05));

    // Smooth curves and exponents parse.
    assert!(Path::svg("M0,0 C10,0 10,10 0,10 S-10,20 0,20 Q5,25 10,20 T20,20 l1e1-2.5e0").is_ok());

    for bad in ["M0 0 L", "10 10", "M0 0 X5 5"] {
        assert!(Path::svg(bad).is_err(), "{bad}");
    }
}

#[test]
fn flattening_stays_within_tolerance() {
    let mut circle = Path::new();
    circle.add_circle(p(0.0, 0.0), 100.0);
    for line in circle.flatten(0.25) {
        assert!(line.closed);
        for q in line.points {
            assert!(near(q.x.hypot(q.y), 100.0, 0.3));
        }
    }
}

#[test]
fn strokes_width_caps_joins_dashes() {
    let mut line = Path::new();
    line.move_to(p(0.0, 0.0)).line_to(p(10.0, 0.0));
    let has = |path: &Path, x: f32, y: f32| path.contains(p(x, y), FillRule::NonZero);

    let butt = line.stroked(&style(2.0), 0.25);
    assert!(has(&butt, 5.0, 0.9) && !has(&butt, 5.0, 1.1) && !has(&butt, -0.5, 0.0));
    let square = line.stroked(
        &StrokeStyle {
            cap: LineCap::Square,
            ..style(2.0)
        },
        0.25,
    );
    assert!(has(&square, -0.9, 0.9));
    let round = line.stroked(
        &StrokeStyle {
            cap: LineCap::Round,
            ..style(2.0)
        },
        0.25,
    );
    assert!(has(&round, -0.9, 0.0) && !has(&round, -0.9, 0.9));

    // A right-angle corner: the miter fills the outer corner, a bevel cuts it off.
    let mut corner = Path::new();
    corner
        .move_to(p(0.0, 0.0))
        .line_to(p(10.0, 0.0))
        .line_to(p(10.0, 10.0));
    let join = |join, limit| {
        corner.stroked(
            &StrokeStyle {
                join,
                miter_limit: limit,
                ..style(2.0)
            },
            0.25,
        )
    };
    assert!(has(&join(LineJoin::Miter, 4.0), 10.9, -0.9));
    assert!(!has(&join(LineJoin::Bevel, 4.0), 10.9, -0.9));
    assert!(
        !has(&join(LineJoin::Miter, 1.0), 10.9, -0.9),
        "past the miter limit, miters bevel"
    );

    let dashed = |phase| {
        line.stroked(
            &StrokeStyle {
                dash: vec![2.0, 2.0],
                dash_phase: phase,
                ..style(2.0)
            },
            0.25,
        )
    };
    let dashes = dashed(0.0);
    assert!(has(&dashes, 1.0, 0.0) && !has(&dashes, 3.0, 0.0) && has(&dashes, 5.0, 0.0));
    let shifted = dashed(2.0);
    assert!(!has(&shifted, 1.0, 0.0) && has(&shifted, 3.0, 0.0));
}

#[test]
fn transforms_scale_then_move() {
    let mut square = Path::new();
    square.add_rect(Rect::new(0.0, 0.0, 1.0, 1.0));
    let r = square.transformed(24.0, 24.0, 100.0, 50.0).bounds();
    assert!(near(r.x, 100.0, 1e-4) && near(r.y, 50.0, 1e-4) && near(r.width, 24.0, 1e-4));
}

#[test]
fn svg_path_data_takes_only_finite_numbers_of_reasonable_size() {
    for bad in [
        "M nan 0 L 1 1",
        "M 0 0 L 1 inf",
        "M 0 0 L 1e10 1",
        "M 0 0 L -1e39 1",
    ] {
        assert!(Path::svg(bad).is_err(), "{bad}");
    }
    assert!(Path::svg("M 0 0 L 1e9 -1e9").is_ok());
}

#[test]
fn a_dash_pattern_of_odd_length_is_used_written_twice() {
    let mut line = Path::new();
    line.move_to(p(0.0, 0.0)).line_to(p(20.0, 0.0));
    let has = |path: &Path, x: f32| path.contains(p(x, 0.0), FillRule::NonZero);
    let dashes = |dash: &[f32]| {
        line.stroked(
            &StrokeStyle {
                dash: dash.to_vec(),
                ..style(2.0)
            },
            0.25,
        )
    };

    let single = dashes(&[4.0]);
    assert!(has(&single, 2.0) && !has(&single, 6.0) && has(&single, 10.0));

    let three = dashes(&[4.0, 2.0, 1.0]);
    assert!(
        has(&three, 2.0)
            && !has(&three, 5.0)
            && has(&three, 6.5)
            && !has(&three, 9.0)
            && has(&three, 12.0)
    );
}

#[test]
fn strokes_end_whatever_the_tolerance_and_the_dash_pattern() {
    let mut line = Path::new();
    line.move_to(p(0.0, 0.0)).line_to(p(10.0, 0.0));
    // A tolerance of 0 asks for infinitely many segments around a round cap.
    let round = line.stroked(
        &StrokeStyle {
            cap: LineCap::Round,
            ..style(2.0)
        },
        0.0,
    );
    assert!(round.contains(p(-0.9, 0.0), FillRule::NonZero));

    // Far more dashes than are drawn, on a line so long that a dash does not shorten what is left.
    let mut long_line = Path::new();
    long_line.move_to(p(0.0, 0.0)).line_to(p(1e9, 0.0));
    let dashes = long_line.stroked(
        &StrokeStyle {
            dash: vec![0.01, 0.01],
            ..style(2.0)
        },
        0.25,
    );
    assert!(dashes.contains(p(0.005, 0.0), FillRule::NonZero));
}

#[test]
fn adding_an_empty_path_changes_nothing() {
    let mut path = Path::new();
    path.move_to(p(1.0, 1.0)).line_to(p(5.0, 1.0));
    path.add_path(&Path::new());
    path.line_to(p(5.0, 5.0)); // goes on from (5, 1), in the same subpath
    let lines = path.flatten(0.25);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].points, [p(1.0, 1.0), p(5.0, 1.0), p(5.0, 5.0)]);
    assert!(!lines[0].closed);
}

#[test]
fn a_path_added_to_itself_gets_a_copy_of_what_it_had() {
    let mut path = Path::new();
    path.move_to(p(0.0, 0.0))
        .line_to(p(4.0, 0.0))
        .line_to(p(4.0, 4.0))
        .close();
    let mut expected = path.clone();
    expected.add_path(&path.clone());
    let copy = path.clone();
    path.add_path(&copy);
    let (lines, want) = (path.flatten(0.25), expected.flatten(0.25));
    assert_eq!(lines.len(), 2);
    assert_eq!(lines, want);
}
