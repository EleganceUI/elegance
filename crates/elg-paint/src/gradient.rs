//! Gradients and the paint a shape can be filled with.

use crate::{Color, linear_to_srgb, srgb_to_linear};
use elg_animation::Interpolate;
use elg_geometry::Point;

/// A position relative to the bounds of the shape being filled: `(0, 0)` is the top-leading
/// corner and `(1, 1)` the bottom-trailing one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitPoint {
    /// Horizontal fraction, 0 at the leading edge.
    pub x: f32,
    /// Vertical fraction, 0 at the top edge.
    pub y: f32,
}

impl Default for UnitPoint {
    /// The centre.
    fn default() -> Self {
        Self::CENTER
    }
}

impl UnitPoint {
    /// The centre.
    pub const CENTER: Self = Self::new(0.5, 0.5);
    /// The middle of the top edge.
    pub const TOP: Self = Self::new(0.5, 0.0);
    /// The middle of the bottom edge.
    pub const BOTTOM: Self = Self::new(0.5, 1.0);
    /// The middle of the leading edge.
    pub const LEADING: Self = Self::new(0.0, 0.5);
    /// The middle of the trailing edge.
    pub const TRAILING: Self = Self::new(1.0, 0.5);

    /// A point from its two fractions.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// The point inside `bounds`.
    pub fn resolve(self, bounds: elg_geometry::Rect) -> Point {
        Point::new(
            bounds.x + self.x * bounds.width,
            bounds.y + self.y * bounds.height,
        )
    }
}

/// A colour at a position along a gradient, `location` running 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    /// The colour at `location`.
    pub color: Color,
    /// Where along the gradient, 0 to 1.
    pub location: f32,
}

impl GradientStop {
    /// A stop of `color` at `location`.
    pub const fn new(color: Color, location: f32) -> Self {
        Self { color, location }
    }
}

/// Colours along a gradient. Stops need not be sorted; the end colours continue past the first and
/// last stop.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stops(pub Vec<GradientStop>);

impl Stops {
    /// Evenly spaced stops from `colors`.
    pub fn evenly(colors: &[Color]) -> Self {
        let last = colors.len().saturating_sub(1).max(1) as f32;
        Self(
            colors
                .iter()
                .enumerate()
                .map(|(i, &color)| GradientStop::new(color, i as f32 / last))
                .collect(),
        )
    }

    /// The stops ordered by location, with NaN locations treated as 0.
    pub fn sorted(&self) -> Vec<GradientStop> {
        let mut stops: Vec<GradientStop> = self
            .0
            .iter()
            .map(|s| GradientStop {
                location: if s.location.is_nan() { 0.0 } else { s.location },
                ..*s
            })
            .collect();
        stops.sort_by(|a, b| a.location.total_cmp(&b.location));
        stops
    }

    /// The colour at `t` as `[r, g, b, a]` in linear light, premultiplied. Stops are mixed in
    /// premultiplied sRGB, which is how CSS gradients behave. `t` outside 0 to 1 gives the end
    /// colours; no stops give transparent.
    pub fn linear_premultiplied_at(&self, t: f32) -> [f32; 4] {
        let stops = self.sorted();
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let premultiplied = match stops.as_slice() {
            [] => [0.0; 4],
            [only] => only.color.premultiplied_srgb(),
            [first, ..] if t <= first.location => first.color.premultiplied_srgb(),
            [.., last] if t >= last.location => last.color.premultiplied_srgb(),
            _ => {
                let upper = stops
                    .iter()
                    .position(|s| s.location >= t)
                    .unwrap_or(stops.len() - 1);
                let (a, b) = (stops[upper - 1], stops[upper]);
                let span = b.location - a.location;
                let k = if span > 0.0 {
                    (t - a.location) / span
                } else {
                    1.0
                };
                let (pa, pb) = (a.color.premultiplied_srgb(), b.color.premultiplied_srgb());
                std::array::from_fn(|i| pa[i] + (pb[i] - pa[i]) * k)
            }
        };
        to_linear_premultiplied(premultiplied)
    }
}

fn to_linear_premultiplied([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    if a <= 0.0 {
        return [0.0; 4];
    }
    [
        srgb_to_linear(r / a) * a,
        srgb_to_linear(g / a) * a,
        srgb_to_linear(b / a) * a,
        a,
    ]
}

/// Converts a linear premultiplied colour back to straight sRGB. Used by tests and the CPU
/// fallbacks.
pub fn linear_premultiplied_to_srgb([r, g, b, a]: [f32; 4]) -> Color {
    if a <= 0.0 {
        return Color::CLEAR;
    }
    Color::new(
        linear_to_srgb(r / a),
        linear_to_srgb(g / a),
        linear_to_srgb(b / a),
        a,
    )
}

/// Colours that change along a line between two points.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearGradient {
    /// The colours.
    pub stops: Stops,
    /// Where location 0 is.
    pub start: UnitPoint,
    /// Where location 1 is.
    pub end: UnitPoint,
}

/// Colours that change with the distance from a centre, in points.
#[derive(Debug, Clone, PartialEq)]
pub struct RadialGradient {
    /// The colours.
    pub stops: Stops,
    /// The centre.
    pub center: UnitPoint,
    /// The distance at location 0, in points.
    pub start_radius: f32,
    /// The distance at location 1, in points.
    pub end_radius: f32,
}

/// Like [`RadialGradient`], but the distances are fractions of the shape's width and height, so
/// the rings are ellipses.
#[derive(Debug, Clone, PartialEq)]
pub struct EllipticalGradient {
    /// The colours.
    pub stops: Stops,
    /// The centre.
    pub center: UnitPoint,
    /// The distance at location 0, as a fraction of the size.
    pub start_radius: f32,
    /// The distance at location 1, as a fraction of the size.
    pub end_radius: f32,
}

/// Colours that change with the angle around a centre, clockwise on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct AngularGradient {
    /// The colours.
    pub stops: Stops,
    /// The centre.
    pub center: UnitPoint,
    /// The angle at location 0, in degrees.
    pub start_angle: f32,
    /// The angle at location 1, in degrees.
    pub end_angle: f32,
}

/// A blurred copy of what is behind the shape, optionally adjusted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackdropFill {
    /// Blur radius in points.
    pub blur: f32,
    /// Saturation, 1 for none.
    pub saturation: f32,
    /// Added brightness, 0 for none.
    pub brightness: f32,
    /// Film-grain amount, 0 for none.
    pub noise: f32,
    /// What a renderer that draws fewer effects fills the shape with instead of a blur: the
    /// theme's background colour in the window's colour scheme. The view layer sets it.
    pub tint: Color,
}

impl Default for BackdropFill {
    fn default() -> Self {
        Self {
            blur: 20.0,
            saturation: 1.0,
            brightness: 0.0,
            noise: 0.0,
            tint: Color::WHITE,
        }
    }
}

/// What a shape is filled with.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeStyle {
    /// A single colour.
    Color(Color),
    /// A linear gradient.
    Linear(LinearGradient),
    /// A radial gradient.
    Radial(RadialGradient),
    /// An elliptical gradient.
    Elliptical(EllipticalGradient),
    /// An angular gradient.
    Angular(AngularGradient),
    /// A blurred backdrop.
    Backdrop(BackdropFill),
}

impl Default for ShapeStyle {
    fn default() -> Self {
        Self::Color(Color::CLEAR)
    }
}

impl From<Color> for ShapeStyle {
    fn from(color: Color) -> Self {
        Self::Color(color)
    }
}

impl Interpolate for ShapeStyle {
    /// Colours blend, backdrops blend field by field, anything else snaps to the target.
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        match (self, to) {
            (Self::Color(a), Self::Color(b)) => Self::Color(a.interpolate(b, t)),
            (Self::Backdrop(a), Self::Backdrop(b)) => Self::Backdrop(BackdropFill {
                blur: a.blur.interpolate(&b.blur, t),
                saturation: a.saturation.interpolate(&b.saturation, t),
                brightness: a.brightness.interpolate(&b.brightness, t),
                noise: a.noise.interpolate(&b.noise, t),
                tint: a.tint.interpolate(&b.tint, t),
            }),
            _ => to.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stops(colors: &[(Color, f32)]) -> Stops {
        Stops(
            colors
                .iter()
                .map(|&(c, l)| GradientStop::new(c, l))
                .collect(),
        )
    }

    #[test]
    fn the_end_colours_continue_past_the_first_and_last_stop() {
        let s = stops(&[(Color::BLACK, 0.25), (Color::WHITE, 0.75)]);
        assert_eq!(s.linear_premultiplied_at(0.0), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(s.linear_premultiplied_at(1.0), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(s.linear_premultiplied_at(f32::NAN), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn stops_mix_in_srgb_then_convert_to_linear() {
        let s = Stops::evenly(&[Color::BLACK, Color::WHITE]);
        let [r, g, b, a] = s.linear_premultiplied_at(0.5);
        let expected = srgb_to_linear(0.5);
        assert!(
            (r - expected).abs() < 1e-6
                && (g - expected).abs() < 1e-6
                && (b - expected).abs() < 1e-6
                && a == 1.0
        );
    }

    #[test]
    fn stops_are_sorted_and_mixing_is_premultiplied() {
        let unsorted = stops(&[(Color::WHITE, 1.0), (Color::CLEAR, 0.0)]);
        // Half way from transparent to white is half-opaque white, not gray: the colour channels
        // of a transparent stop do not count.
        let [r, _, _, a] = unsorted.linear_premultiplied_at(0.5);
        assert_eq!(a, 0.5);
        assert!(
            (r - 0.5).abs() < 1e-6,
            "premultiplied white at half alpha is 0.5, got {r}"
        );
    }

    #[test]
    fn no_stops_and_one_stop() {
        assert_eq!(Stops::default().linear_premultiplied_at(0.5), [0.0; 4]);
        assert_eq!(
            Stops::evenly(&[Color::WHITE]).linear_premultiplied_at(0.3),
            [1.0; 4]
        );
    }

    #[test]
    fn unit_points_resolve_inside_bounds() {
        let p = UnitPoint::new(0.25, 1.0).resolve(elg_geometry::Rect::new(10.0, 20.0, 40.0, 10.0));
        assert_eq!((p.x, p.y), (20.0, 30.0));
    }

    #[test]
    fn shape_styles_blend_colours_and_backdrops_and_snap_otherwise() {
        let a = ShapeStyle::Color(Color::BLACK);
        let b = ShapeStyle::Color(Color::WHITE);
        assert_eq!(
            a.interpolate(&b, 0.5),
            ShapeStyle::Color(Color::rgb(0.5, 0.5, 0.5))
        );
        let backdrop = ShapeStyle::Backdrop(BackdropFill {
            blur: 10.0,
            ..BackdropFill::default()
        });
        let more = ShapeStyle::Backdrop(BackdropFill {
            blur: 30.0,
            ..BackdropFill::default()
        });
        let ShapeStyle::Backdrop(mid) = backdrop.interpolate(&more, 0.5) else {
            panic!("not a backdrop")
        };
        assert_eq!(mid.blur, 20.0);
        assert_eq!(a.interpolate(&backdrop, 0.1), backdrop);
    }
}
