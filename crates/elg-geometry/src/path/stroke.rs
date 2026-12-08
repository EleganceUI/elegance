//! Turning a path's outline into a fillable path: caps, joins and dashes.
//!
//! The stroke is a union of convex pieces (a quad per segment, a polygon or disc per join and
//! cap). Every piece is wound the same way, so filling the result with the non-zero rule gives
//! the union.

use super::Path;
use crate::Point;
use elg_core::{clamped_cast, cpp_max, cpp_min, log_warning};
use std::f64::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};

/// The most dashes one polyline produces; the rest are not drawn.
const MAX_DASHES: usize = 100_000;

/// How the ends of open subpaths and dashes look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineCap {
    /// Flat, ending at the point.
    #[default]
    Butt,
    /// A half disc past the point.
    Round,
    /// A half square past the point.
    Square,
}

/// How two segments meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineJoin {
    /// A pointed corner, limited by the miter limit.
    #[default]
    Miter,
    /// A rounded corner.
    Round,
    /// A flattened corner.
    Bevel,
}

/// The look of a stroked outline.
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeStyle {
    /// Line width. Zero or less strokes nothing.
    pub width: f32,
    /// The end style.
    pub cap: LineCap,
    /// The corner style.
    pub join: LineJoin,
    /// How far a miter may reach, as a multiple of half the width, before it falls back to a bevel.
    pub miter_limit: f32,
    /// Alternating drawn and skipped lengths. Empty draws a solid line.
    pub dash: Vec<f32>,
    /// How far into the dash pattern the line starts.
    pub dash_phase: f32,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 4.0,
            dash: Vec::new(),
            dash_phase: 0.0,
        }
    }
}

type Vector = (f32, f32);

fn normalized((x, y): Vector) -> Vector {
    let length = x.hypot(y);
    if length > 0.0 {
        (x / length, y / length)
    } else {
        (0.0, 0.0)
    }
}

fn perp((x, y): Vector) -> Vector {
    (-y, x)
}

fn offset(at: Point, direction: Vector, by: f32) -> Point {
    Point::new(at.x + direction.0 * by, at.y + direction.1 * by)
}

struct Stroker<'a> {
    out: Path,
    style: &'a StrokeStyle,
    half: f32,
    tolerance: f32,
}

impl Stroker<'_> {
    fn polygon(&mut self, points: &[Point]) {
        if points.len() < 3 {
            return;
        }
        let area: f32 = (0..points.len())
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                a.x * b.y - b.x * a.y
            })
            .sum();
        let ordered: Vec<Point> = if area < 0.0 {
            points.to_vec()
        } else {
            points.iter().rev().copied().collect()
        };
        self.out.move_to(ordered[0]);
        for &point in &ordered[1..] {
            self.out.line_to(point);
        }
        self.out.close();
    }

    fn disc(&mut self, center: Point) {
        let radius = f64::from(self.half);
        let angle = (1.0 - f64::from(self.tolerance) / cpp_max(radius, 1e-3))
            .max(-1.0)
            .acos();
        let n: i32 = clamped_cast((PI / angle).ceil(), 8, 256);
        let points: Vec<Point> = (0..n)
            .map(|i| {
                let t = 2.0 * PI * f64::from(i) / f64::from(n);
                Point::new(
                    center.x + (radius * t.cos()) as f32,
                    center.y + (radius * t.sin()) as f32,
                )
            })
            .collect();
        self.polygon(&points);
    }

    fn cap(&mut self, at: Point, direction: Vector) {
        match self.style.cap {
            LineCap::Butt => {}
            LineCap::Round => self.disc(at),
            LineCap::Square => {
                let side = perp(direction);
                let ahead = offset(at, direction, self.half);
                let quad = [
                    offset(at, side, self.half),
                    offset(ahead, side, self.half),
                    offset(ahead, side, -self.half),
                    offset(at, side, -self.half),
                ];
                self.polygon(&quad);
            }
        }
    }

    fn join(&mut self, at: Point, incoming: Vector, outgoing: Vector) {
        let cross = incoming.0 * outgoing.1 - incoming.1 * outgoing.0;
        let dot = incoming.0 * outgoing.0 + incoming.1 * outgoing.1;
        if cross.abs() < 1e-6 && dot > 0.0 {
            return;
        }
        if self.style.join == LineJoin::Round {
            self.disc(at);
            return;
        }
        let side = if cross > 0.0 { -1.0 } else { 1.0 };
        let a = offset(at, perp(incoming), self.half * side);
        let b = offset(at, perp(outgoing), self.half * side);
        if self.style.join == LineJoin::Miter {
            let cos_half = ((1.0 + dot) / 2.0).max(0.0).sqrt();
            if cos_half > 1e-4 && 1.0 / cos_half <= self.style.miter_limit {
                let (px, py) = (perp(incoming), perp(outgoing));
                let bisector = normalized((px.0 + py.0, px.1 + py.1));
                let tip = offset(at, bisector, self.half / cos_half * side);
                self.polygon(&[at, a, tip, b]);
                return;
            }
        }
        self.polygon(&[at, a, b]);
    }

    fn polyline(&mut self, points: &[Point], closed: bool) {
        let n = points.len();
        if n == 1 {
            let at = points[0];
            match self.style.cap {
                LineCap::Round => self.disc(at),
                LineCap::Square => {
                    let h = self.half;
                    self.polygon(&[
                        Point::new(at.x - h, at.y - h),
                        Point::new(at.x + h, at.y - h),
                        Point::new(at.x + h, at.y + h),
                        Point::new(at.x - h, at.y + h),
                    ]);
                }
                LineCap::Butt => {}
            }
            return;
        }
        let count = if closed { n } else { n - 1 };
        let directions: Vec<Vector> = (0..count)
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                normalized((b.x - a.x, b.y - a.y))
            })
            .collect();
        for (i, &direction) in directions.iter().enumerate() {
            let (a, b) = (points[i], points[(i + 1) % n]);
            let side = perp(direction);
            let (h, l) = (self.half, -self.half);
            self.polygon(&[
                offset(a, side, h),
                offset(b, side, h),
                offset(b, side, l),
                offset(a, side, l),
            ]);
        }
        if closed {
            for i in 0..n {
                self.join(
                    points[i],
                    directions[(i + count - 1) % count],
                    directions[i],
                );
            }
        } else {
            for i in 1..n - 1 {
                self.join(points[i], directions[i - 1], directions[i]);
            }
            let front = normalized((points[0].x - points[1].x, points[0].y - points[1].y));
            let back = normalized((
                points[n - 1].x - points[n - 2].x,
                points[n - 1].y - points[n - 2].y,
            ));
            self.cap(points[0], front);
            self.cap(points[n - 1], back);
        }
    }
}

/// Splits a polyline into the drawn stretches of the dash pattern.
fn dashed(points: &[Point], closed: bool, style: &StrokeStyle) -> Vec<Vec<Point>> {
    let mut pattern = style.dash.clone();
    if pattern.len() % 2 == 1 {
        pattern.extend_from_within(..);
    }
    let lengths: Vec<f32> = pattern.iter().map(|&d| cpp_max(d, 0.0)).collect();
    let total: f32 = lengths.iter().sum();
    let solid = || {
        let mut all = points.to_vec();
        if closed {
            all.push(points[0]);
        }
        vec![all]
    };
    if total <= 0.0 {
        return solid();
    }
    let mut phase = style.dash_phase % total;
    if phase.is_nan() {
        phase = 0.0;
    } else if phase < 0.0 {
        phase += total;
    }
    let n = lengths.len();
    let (mut index, mut remaining, mut on) = (0, lengths[0], true);
    while phase > 0.0 {
        let step = cpp_min(phase, remaining);
        phase -= step;
        remaining -= step;
        if remaining <= 0.0 {
            index = (index + 1) % n;
            remaining = lengths[index];
            on = index % 2 == 0;
        }
    }
    let mut pieces = Vec::new();
    let mut current: Vec<Point> = if on { vec![points[0]] } else { Vec::new() };
    let segments = if closed {
        points.len()
    } else {
        points.len() - 1
    };
    for i in 0..segments {
        let (from, to) = (points[i], points[(i + 1) % points.len()]);
        let length = (to.x - from.x).hypot(to.y - from.y);
        if !(length > 0.0 && length.is_finite()) {
            continue;
        }
        let direction = ((to.x - from.x) / length, (to.y - from.y) / length);
        let (mut at, mut left) = (from, length);
        while left > 0.0 {
            let step = cpp_min(left, remaining);
            at = offset(at, direction, step);
            left -= step;
            remaining -= step;
            if on {
                current.push(at);
            }
            if remaining <= 1e-6 {
                if on && current.len() > 1 {
                    pieces.push(std::mem::take(&mut current));
                    if pieces.len() >= MAX_DASHES {
                        static WARNED: AtomicBool = AtomicBool::new(false);
                        if !WARNED.swap(true, Ordering::Relaxed) {
                            log_warning(&format!(
                                "a dashed stroke has more than {MAX_DASHES} dashes; the rest isn't drawn"
                            ));
                        }
                        return pieces;
                    }
                }
                current.clear();
                index = (index + 1) % n;
                remaining = lengths[index];
                on = index % 2 == 0;
                if on {
                    current.push(at);
                }
            }
        }
    }
    if on && current.len() > 1 {
        pieces.push(current);
    }
    pieces
}

impl Path {
    /// The outline of this path drawn with `style`, as a path to fill with the non-zero rule.
    /// Empty when the width is zero or less.
    pub fn stroked(&self, style: &StrokeStyle, tolerance: f32) -> Path {
        let mut stroker = Stroker {
            out: Path::new(),
            style,
            half: style.width / 2.0,
            tolerance,
        };
        if style.width <= 0.0 {
            return stroker.out;
        }
        for line in self.flatten(tolerance) {
            if line.points.is_empty() {
                continue;
            }
            if style.dash.is_empty() {
                stroker.polyline(&line.points, line.closed && line.points.len() > 2);
            } else {
                for piece in dashed(&line.points, line.closed, style) {
                    stroker.polyline(&piece, false);
                }
            }
        }
        stroker.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FillRule, Rect};

    fn p(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    fn line(length: f32) -> Path {
        let mut path = Path::new();
        path.move_to(p(0.0, 0.0)).line_to(p(length, 0.0));
        path
    }

    fn style(width: f32) -> StrokeStyle {
        StrokeStyle {
            width,
            ..StrokeStyle::default()
        }
    }

    #[test]
    fn a_butt_stroke_covers_the_line_and_nothing_beyond_its_ends() {
        let stroke = line(10.0).stroked(&style(2.0), 0.25);
        assert_eq!(stroke.bounds(), Rect::new(0.0, -1.0, 10.0, 2.0));
        assert!(stroke.contains(p(5.0, 0.5), FillRule::NonZero));
        assert!(!stroke.contains(p(-0.5, 0.0), FillRule::NonZero));
    }

    #[test]
    fn caps_extend_past_the_ends() {
        let square = StrokeStyle {
            cap: LineCap::Square,
            ..style(2.0)
        };
        assert_eq!(
            line(10.0).stroked(&square, 0.25).bounds(),
            Rect::new(-1.0, -1.0, 12.0, 2.0)
        );
        let round = StrokeStyle {
            cap: LineCap::Round,
            ..style(2.0)
        };
        let b = line(10.0).stroked(&round, 0.05).bounds();
        assert!((b.x + 1.0).abs() < 0.01 && (b.width - 12.0).abs() < 0.02);
    }

    #[test]
    fn a_width_of_zero_or_less_strokes_nothing_and_nan_builds_nan_geometry() {
        for width in [0.0, -1.0] {
            assert!(line(10.0).stroked(&style(width), 0.25).is_empty());
        }
        let nan = line(10.0).stroked(&style(f32::NAN), 0.25);
        assert!(
            !nan.is_empty(),
            "a NaN width is not rejected, as in the C++"
        );
    }

    #[test]
    fn a_nan_dash_length_freezes_the_pattern_at_that_entry() {
        let pieces = |dash: &[f32]| {
            let style = StrokeStyle {
                dash: dash.to_vec(),
                ..style(2.0)
            };
            dashed(&[p(0.0, 0.0), p(10.0, 0.0)], false, &style)
        };
        // {1, NaN}: the first dash is drawn, then the NaN gap lasts to the end.
        let frozen = pieces(&[1.0, f32::NAN]);
        assert_eq!(frozen.len(), 1);
        assert_eq!(frozen[0].last().map(|q| q.x), Some(1.0));
        // {NaN, 1}: index 0 is a drawing entry that never ends, so the line is one piece.
        let solid = pieces(&[f32::NAN, 1.0]);
        assert_eq!(solid.len(), 1);
        assert_eq!(solid[0].last().map(|q| q.x), Some(10.0));
    }

    #[test]
    fn miter_joins_reach_the_corner_until_the_limit_bevels_them() {
        let mut corner = Path::new();
        corner
            .move_to(p(0.0, 0.0))
            .line_to(p(10.0, 0.0))
            .line_to(p(10.0, 10.0));
        let mitered = corner.stroked(&style(2.0), 0.25);
        assert!(mitered.contains(p(10.9, -0.9), FillRule::NonZero));
        let bevel = StrokeStyle {
            miter_limit: 1.0,
            ..style(2.0)
        };
        assert!(
            !corner
                .stroked(&bevel, 0.25)
                .contains(p(10.9, -0.9), FillRule::NonZero)
        );
    }

    #[test]
    fn a_single_point_draws_a_dot_only_with_round_or_square_caps() {
        let mut dot = Path::new();
        dot.move_to(p(5.0, 5.0));
        assert!(dot.stroked(&style(4.0), 0.25).is_empty());
        let square = StrokeStyle {
            cap: LineCap::Square,
            ..style(4.0)
        };
        assert_eq!(
            dot.stroked(&square, 0.25).bounds(),
            Rect::new(3.0, 3.0, 4.0, 4.0)
        );
    }

    #[test]
    fn closed_paths_are_joined_all_the_way_round() {
        let mut square = Path::new();
        square.add_rect(Rect::new(0.0, 0.0, 10.0, 10.0));
        let stroke = square.stroked(&style(2.0), 0.25);
        assert_eq!(stroke.bounds(), Rect::new(-1.0, -1.0, 12.0, 12.0));
        assert!(!stroke.contains(p(5.0, 5.0), FillRule::NonZero));
        assert!(stroke.contains(p(-0.9, -0.9), FillRule::NonZero));
    }

    #[test]
    fn dashes_alternate_and_odd_patterns_repeat() {
        let dashed_line = |dash: &[f32], phase: f32| {
            let style = StrokeStyle {
                dash: dash.to_vec(),
                dash_phase: phase,
                ..style(2.0)
            };
            dashed(&[p(0.0, 0.0), p(10.0, 0.0)], false, &style)
        };
        let pieces = dashed_line(&[2.0, 3.0], 0.0);
        let spans: Vec<(f32, f32)> = pieces.iter().map(|d| (d[0].x, d[d.len() - 1].x)).collect();
        assert_eq!(spans, [(0.0, 2.0), (5.0, 7.0)]);
        assert_eq!(dashed_line(&[4.0], 0.0).len(), 2);
        assert_eq!(dashed_line(&[4.0], 0.0), dashed_line(&[4.0, 4.0], 0.0));
        let shifted = dashed_line(&[2.0, 3.0], 1.0);
        assert_eq!((shifted[0][0].x, shifted[0][1].x), (0.0, 1.0));
        assert_eq!(dashed_line(&[2.0, 3.0], -1.0)[0][0].x, 1.0);
    }

    #[test]
    fn negative_and_all_zero_dashes_draw_solid_lines() {
        let solid = |dash: &[f32]| {
            let style = StrokeStyle {
                dash: dash.to_vec(),
                ..style(2.0)
            };
            dashed(&[p(0.0, 0.0), p(10.0, 0.0)], false, &style)
        };
        assert_eq!(solid(&[0.0, 0.0]).len(), 1);
        assert_eq!(solid(&[-1.0, -2.0]).len(), 1);
        assert_eq!(solid(&[2.0, -3.0]).len(), 5);
    }

    #[test]
    fn strokes_end_whatever_the_tolerance_and_the_dash_pattern() {
        let mut path = Path::new();
        path.add_circle(p(0.0, 0.0), 50.0);
        for tolerance in [0.0, f32::NAN, 1e-9, 1e9] {
            for dash in [vec![], vec![f32::NAN, 1.0], vec![f32::INFINITY]] {
                let style = StrokeStyle {
                    cap: LineCap::Round,
                    join: LineJoin::Round,
                    dash,
                    ..style(3.0)
                };
                let _ = path.stroked(&style, tolerance);
            }
        }
        // Tiny dashes hit the dash limit instead of running away.
        let tiny = StrokeStyle {
            dash: vec![1e-9, 1e-9],
            ..style(3.0)
        };
        let _ = path.stroked(&tiny, 1e9);
    }
}
