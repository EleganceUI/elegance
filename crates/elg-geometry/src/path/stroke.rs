//! Turning a path's outline into a fillable path: caps, joins and dashes.
//!
//! The stroke is a union of convex pieces (a quad per segment, a polygon or disc per join and
//! cap). Every piece is wound the same way, so filling the result with the non-zero rule gives
//! the union.

use super::Path;
use crate::Point;
use elg_core::{clamped_cast, log_warning};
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
    Round,
    Bevel,
}

/// The look of a stroked outline.
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeStyle {
    /// Line width. Zero or less strokes nothing.
    pub width: f32,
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
        // Compute signed area in f64 relative to points[0] so coordinates far from the origin do
        // not suffer catastrophic f32 cancellation and reverse winding.
        let origin = points[0];
        let (ox, oy) = (f64::from(origin.x), f64::from(origin.y));
        let area: f64 = (0..points.len())
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                let (ax, ay) = (f64::from(a.x) - ox, f64::from(a.y) - oy);
                let (bx, by) = (f64::from(b.x) - ox, f64::from(b.y) - oy);
                ax * by - bx * ay
            })
            .sum();
        if area < 0.0 {
            self.out.move_to(points[0]);
            for &point in &points[1..] {
                self.out.line_to(point);
            }
        } else {
            let mut iter = points.iter().rev();
            if let Some(&first) = iter.next() {
                self.out.move_to(first);
                for &point in iter {
                    self.out.line_to(point);
                }
            }
        }
        self.out.close();
    }

    fn disc(&mut self, center: Point) {
        let radius = f64::from(self.half);
        let angle = (1.0 - f64::from(self.tolerance) / radius.max(1e-3))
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

/// Splits a polyline into dash pieces following `style`, sharing `budget` across all polylines of a path.
fn dashed(
    points: &[Point],
    closed: bool,
    style: &StrokeStyle,
    budget: &mut usize,
) -> Vec<Vec<Point>> {
    if points.is_empty() || *budget == 0 {
        return Vec::new();
    }
    let pattern = if style.dash.len().is_multiple_of(2) {
        style.dash.clone()
    } else {
        let mut doubled = style.dash.clone();
        doubled.extend_from_slice(&style.dash);
        doubled
    };
    let lengths: Vec<f32> = pattern.iter().map(|d| d.max(0.0)).collect();
    let total: f32 = lengths.iter().sum();
    let solid = || {
        let mut all = points.to_vec();
        if closed && points.len() > 1 {
            all.push(points[0]);
        }
        vec![all]
    };
    if !(total > 0.0 && total.is_finite()) {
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
        let step = phase.min(remaining);
        phase -= step;
        remaining -= step;
        if remaining <= 0.0 {
            index = (index + 1) % n;
            remaining = lengths[index];
            on = index % 2 == 0;
        }
    }
    if points.len() == 1 {
        if on {
            *budget = budget.saturating_sub(1);
            return vec![vec![points[0]]];
        }
        return Vec::new();
    }
    let mut pieces = Vec::new();
    let push_piece =
        |pieces: &mut Vec<Vec<Point>>, budget: &mut usize, piece: Vec<Point>| -> bool {
            if *budget == 0 {
                static WARNED: AtomicBool = AtomicBool::new(false);
                if !WARNED.swap(true, Ordering::Relaxed) {
                    log_warning(&format!(
                        "a dashed stroke has more than {MAX_DASHES} dashes; the rest isn't drawn"
                    ));
                }
                return false;
            }
            *budget -= 1;
            pieces.push(piece);
            true
        };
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
            let step = left.min(remaining);
            at = offset(at, direction, step);
            left -= step;
            remaining -= step;
            if on && step > 0.0 {
                current.push(at);
            }
            if remaining <= 1e-6 {
                if on && !current.is_empty() {
                    let piece = std::mem::take(&mut current);
                    if !push_piece(&mut pieces, budget, piece) {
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
    if on && (current.len() > 1 || (current.len() == 1 && remaining <= 1e-6)) {
        let _ = push_piece(&mut pieces, budget, current);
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
        if !(style.width > 0.0 && style.width.is_finite()) {
            return stroker.out;
        }
        let mut dash_budget = MAX_DASHES;
        for line in self.flatten(tolerance) {
            if line.points.is_empty() {
                continue;
            }
            if style.dash.is_empty() {
                stroker.polyline(&line.points, line.closed && line.points.len() > 2);
            } else {
                for piece in dashed(&line.points, line.closed, style, &mut dash_budget) {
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
    fn a_width_of_zero_or_less_or_nan_strokes_nothing() {
        for width in [0.0, -1.0, f32::NAN] {
            assert!(line(10.0).stroked(&style(width), 0.25).is_empty());
        }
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
            let mut budget = MAX_DASHES;
            dashed(&[p(0.0, 0.0), p(10.0, 0.0)], false, &style, &mut budget)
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
            let mut budget = MAX_DASHES;
            dashed(&[p(0.0, 0.0), p(10.0, 0.0)], false, &style, &mut budget)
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

    #[test]
    fn strokes_far_from_the_origin_keep_consistent_winding_and_infinite_width_is_empty() {
        let mut far = Path::new();
        far.move_to(p(50_000.0, 50_000.0))
            .line_to(p(50_010.0, 50_000.0))
            .line_to(p(50_010.0, 50_010.0));
        let stroke = far.stroked(&style(1.0), 0.25);
        assert!(stroke.contains(p(50_005.0, 50_000.0), FillRule::NonZero));
        assert!(stroke.contains(p(50_010.0, 50_005.0), FillRule::NonZero));
        assert!(stroke.contains(p(50_010.0, 50_000.0), FillRule::NonZero));

        assert!(line(10.0).stroked(&style(f32::INFINITY), 0.25).is_empty());
    }
}
