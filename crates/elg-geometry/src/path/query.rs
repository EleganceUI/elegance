//! Flattening, bounds and hit testing.

use super::{Path, Segment};
use crate::{Point, Rect};
use elg_core::clamped_cast;

/// How overlapping or self-crossing outlines decide what is inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillRule {
    /// Inside when the outline winds around the point at all.
    #[default]
    NonZero,
    /// Inside when a ray from the point crosses the outline an odd number of times.
    EvenOdd,
}

/// A path flattened to straight lines.
#[derive(Debug, Clone, PartialEq)]
pub struct Polyline {
    /// The vertices, in order.
    pub points: Vec<Point>,
    /// Whether the subpath was closed. A closed polyline does not repeat its first point.
    pub closed: bool,
}

/// Points that make a curve with second difference `d` stay within `tolerance` of it. `degree` is
/// 1/4 for quadratics and 3/4 for cubics.
fn subdivisions(d: f32, degree: f32, tolerance: f32) -> i32 {
    let pieces = (degree * d / tolerance.max(1e-4)).sqrt().ceil();
    clamped_cast(f64::from(pieces), 1, 1000)
}

fn length(x: f32, y: f32) -> f32 {
    x.hypot(y)
}

impl Path {
    /// Replaces curves with lines that stay within `tolerance` of them.
    ///
    /// Each subpath becomes one [`Polyline`]. Consecutive vertices closer than 1e-6 on both axes
    /// are merged, and a closed polyline drops a last vertex equal to its first.
    pub fn flatten(&self, tolerance: f32) -> Vec<Polyline> {
        let mut lines: Vec<Polyline> = Vec::new();
        let mut current = Point::default();
        for segment in self.segments() {
            match segment {
                Segment::Move(to) => {
                    lines.push(Polyline {
                        points: vec![to],
                        closed: false,
                    });
                    current = to;
                }
                Segment::Line(to) => {
                    if let Some(line) = lines.last_mut() {
                        line.points.push(to);
                    }
                    current = to;
                }
                Segment::Quad(control, to) => {
                    let d = length(
                        current.x - 2.0 * control.x + to.x,
                        current.y - 2.0 * control.y + to.y,
                    );
                    let n = subdivisions(d, 0.25, tolerance);
                    if let Some(line) = lines.last_mut() {
                        for i in 1..=n {
                            let t = i as f32 / n as f32;
                            let u = 1.0 - t;
                            line.points.push(Point::new(
                                u * u * current.x + 2.0 * u * t * control.x + t * t * to.x,
                                u * u * current.y + 2.0 * u * t * control.y + t * t * to.y,
                            ));
                        }
                    }
                    current = to;
                }
                Segment::Cubic(c1, c2, to) => {
                    let first =
                        length(current.x - 2.0 * c1.x + c2.x, current.y - 2.0 * c1.y + c2.y);
                    let second = length(c1.x - 2.0 * c2.x + to.x, c1.y - 2.0 * c2.y + to.y);
                    let n = subdivisions(first.max(second), 0.75, tolerance);
                    if let Some(line) = lines.last_mut() {
                        for i in 1..=n {
                            let t = i as f32 / n as f32;
                            let u = 1.0 - t;
                            let (a, b, c, d) =
                                (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                            line.points.push(Point::new(
                                a * current.x + b * c1.x + c * c2.x + d * to.x,
                                a * current.y + b * c1.y + c * c2.y + d * to.y,
                            ));
                        }
                    }
                    current = to;
                }
                Segment::Close => {
                    if let Some(line) = lines.last_mut() {
                        line.closed = true;
                        current = line.points[0];
                    }
                }
            }
        }
        for line in &mut lines {
            let mut write = 0;
            for read in 0..line.points.len() {
                let point = line.points[read];
                if !point.x.is_finite() || !point.y.is_finite() {
                    continue;
                }
                if write == 0
                    || (point.x - line.points[write - 1].x).abs() >= 1e-6
                    || (point.y - line.points[write - 1].y).abs() >= 1e-6
                {
                    line.points[write] = point;
                    write += 1;
                }
            }
            line.points.truncate(write);
            if line.closed && line.points.len() > 1 {
                let first = line.points[0];
                let last = line.points[line.points.len() - 1];
                if (first.x - last.x).abs() < 1e-6 && (first.y - last.y).abs() < 1e-6 {
                    line.points.pop();
                }
            }
        }
        lines
    }

    /// The smallest rectangle that holds the path, measured on the flattened curve. Control
    /// points that the curve does not reach are not included. Empty for an empty path.
    pub fn bounds(&self) -> Rect {
        let mut points = self.flatten(0.1).into_iter().flat_map(|line| line.points);
        let Some(first) = points.next() else {
            return Rect::default();
        };
        let (mut min, mut max) = (first, first);
        for p in points {
            min = Point::new(min.x.min(p.x), min.y.min(p.y));
            max = Point::new(max.x.max(p.x), max.y.max(p.y));
        }
        Rect::new(min.x, min.y, max.x - min.x, max.y - min.y)
    }

    /// Whether `point` is inside the filled path. Every subpath counts as closed, and subpaths
    /// with fewer than three vertices enclose nothing.
    pub fn contains(&self, point: Point, rule: FillRule) -> bool {
        let mut winding = 0_i32;
        for line in self.flatten(0.1) {
            let n = line.points.len();
            if n < 3 {
                continue;
            }
            for i in 0..n {
                let (a, b) = (line.points[i], line.points[(i + 1) % n]);
                let cross = (b.x - a.x) * (point.y - a.y) - (point.x - a.x) * (b.y - a.y);
                if a.y <= point.y {
                    if b.y > point.y && cross > 0.0 {
                        winding += 1;
                    }
                } else if b.y <= point.y && cross < 0.0 {
                    winding -= 1;
                }
            }
        }
        match rule {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => winding % 2 != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn flattening_keeps_corners_and_marks_closed_subpaths() {
        let mut path = Path::new();
        path.add_rect(Rect::new(0.0, 0.0, 4.0, 2.0));
        let lines = path.flatten(0.25);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].closed);
        assert_eq!(
            lines[0].points,
            [p(0.0, 0.0), p(4.0, 0.0), p(4.0, 2.0), p(0.0, 2.0)]
        );
    }

    #[test]
    fn closing_back_onto_the_first_point_does_not_repeat_it() {
        let mut path = Path::new();
        path.move_to(p(0.0, 0.0))
            .line_to(p(3.0, 0.0))
            .line_to(p(0.0, 0.0))
            .close();
        assert_eq!(path.flatten(0.25)[0].points, [p(0.0, 0.0), p(3.0, 0.0)]);
    }

    #[test]
    fn curves_flatten_within_tolerance_and_end_exactly() {
        let mut path = Path::new();
        path.add_circle(p(0.0, 0.0), 10.0);
        let lines = path.flatten(0.05);
        assert!(lines[0].points.len() > 16);
        for q in &lines[0].points {
            assert!((q.x.hypot(q.y) - 10.0).abs() < 0.06);
        }
        assert_eq!(lines[0].points[0], p(10.0, 0.0));
    }

    #[test]
    fn a_lone_move_is_a_single_vertex_and_bounds_of_nothing_are_empty() {
        let mut path = Path::new();
        path.move_to(p(2.0, 3.0));
        assert_eq!(path.flatten(0.25)[0].points, [p(2.0, 3.0)]);
        assert_eq!(Path::new().bounds(), Rect::default());
    }

    #[test]
    fn bounds_cover_the_flattened_curve() {
        let mut path = Path::new();
        path.add_circle(p(5.0, 5.0), 2.0);
        let b = path.bounds();
        assert!((b.x - 3.0).abs() < 0.05 && (b.width - 4.0).abs() < 0.1);
    }

    #[test]
    fn the_fill_rule_decides_inside_a_doubly_wound_square() {
        let mut path = Path::new();
        path.add_rect(Rect::new(0.0, 0.0, 10.0, 10.0));
        path.add_rect(Rect::new(0.0, 0.0, 10.0, 10.0));
        assert!(path.contains(p(5.0, 5.0), FillRule::NonZero));
        assert!(!path.contains(p(5.0, 5.0), FillRule::EvenOdd));
        assert!(!path.contains(p(15.0, 5.0), FillRule::NonZero));
    }

    #[test]
    fn degenerate_subpaths_enclose_nothing() {
        let mut path = Path::new();
        path.move_to(p(0.0, 0.0)).line_to(p(10.0, 10.0)).close();
        assert!(!path.contains(p(5.0, 5.0), FillRule::NonZero));
    }

    #[test]
    fn flattening_terminates_for_wild_numbers() {
        let mut path = Path::new();
        path.move_to(p(0.0, 0.0))
            .cubic_to(p(f32::NAN, 1e30), p(1e30, f32::INFINITY), p(1.0, 1.0));
        assert!(path.flatten(0.0).len() == 1);
        assert!(path.flatten(f32::NAN).len() == 1);
    }
}
