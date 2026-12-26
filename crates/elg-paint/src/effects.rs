//! Blend modes, shadows and layer transforms.

use crate::Color;

/// How a layer combines with what is behind it. The order is the W3C compositing list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    /// Plain source-over.
    #[default]
    Normal,
    /// Multiply.
    Multiply,
    /// Darken.
    Darken,
    /// Colour burn.
    ColorBurn,
    /// Plus darker.
    PlusDarker,
    /// Screen.
    Screen,
    /// Lighten.
    Lighten,
    /// Colour dodge.
    ColorDodge,
    /// Plus lighter.
    PlusLighter,
    /// Overlay.
    Overlay,
    /// Soft light.
    SoftLight,
    /// Hard light.
    HardLight,
    /// Difference.
    Difference,
    /// Exclusion.
    Exclusion,
    /// Hue.
    Hue,
    /// Saturation.
    Saturation,
    /// Colour.
    Color,
    /// Luminosity.
    Luminosity,
}

/// A drop or inner shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    /// The shadow colour.
    pub color: Color,
    /// Blur radius in points; the Gaussian's sigma is half of it.
    pub radius: f32,
    /// Horizontal offset in points.
    pub x: f32,
    /// Vertical offset in points.
    pub y: f32,
    /// How far the shadow grows beyond the shape, in points.
    pub spread: f32,
}

impl Default for Shadow {
    fn default() -> Self {
        Self {
            color: Color::BLACK.with_alpha(0.33),
            radius: 8.0,
            x: 0.0,
            y: 0.0,
            spread: 0.0,
        }
    }
}

/// A 2-by-2 matrix applied to a layer around a pivot, in the coordinates the layer's bounds use:
/// `x' = a x + c y`, `y' = b x + d y`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerTransform {
    /// Matrix entry `a`.
    pub a: f32,
    /// Matrix entry `b`.
    pub b: f32,
    /// Matrix entry `c`.
    pub c: f32,
    /// Matrix entry `d`.
    pub d: f32,
    /// The point that stays where it is.
    pub pivot: elg_geometry::Point,
}

impl LayerTransform {
    /// A rotation by `degrees` clockwise on screen, combined with a scale, about `pivot`.
    pub fn rotate_scale(degrees: f32, sx: f32, sy: f32, pivot: elg_geometry::Point) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        Self {
            a: c * sx,
            b: s * sx,
            c: -s * sy,
            d: c * sy,
            pivot,
        }
    }

    /// A skew (shear) by `x_degrees` along X and `y_degrees` along Y, about `pivot`.
    pub fn skew(x_degrees: f32, y_degrees: f32, pivot: elg_geometry::Point) -> Self {
        Self::from_transform(elg_geometry::Transform2D::skew(x_degrees, y_degrees), pivot)
    }

    /// A layer transform from the linear 2x2 part of `transform`, applied about `pivot`.
    pub fn from_transform(
        transform: elg_geometry::Transform2D,
        pivot: elg_geometry::Point,
    ) -> Self {
        Self {
            a: transform.a,
            b: transform.b,
            c: transform.c,
            d: transform.d,
            pivot,
        }
    }

    /// The linear 2x2 part as a [`Transform2D`](elg_geometry::Transform2D).
    fn linear(&self) -> elg_geometry::Transform2D {
        elg_geometry::Transform2D::from_matrix(self.a, self.b, self.c, self.d, 0.0, 0.0)
    }

    /// The equivalent affine [`Transform2D`](elg_geometry::Transform2D) about `pivot`.
    pub fn to_transform(&self) -> elg_geometry::Transform2D {
        elg_geometry::Transform2D::translation(-self.pivot.x, -self.pivot.y)
            .then(self.linear())
            .translated(self.pivot.x, self.pivot.y)
    }

    /// Whether every entry and the pivot are finite.
    pub fn is_finite(&self) -> bool {
        self.linear().is_finite() && self.pivot.x.is_finite() && self.pivot.y.is_finite()
    }

    /// The determinant of the linear 2x2 matrix (`a * d - b * c`).
    pub fn determinant(&self) -> f32 {
        self.linear().determinant()
    }

    /// Where `point` goes.
    pub fn apply(&self, point: elg_geometry::Point) -> elg_geometry::Point {
        let shifted = self.linear().apply_point(elg_geometry::Point::new(
            point.x - self.pivot.x,
            point.y - self.pivot.y,
        ));

        elg_geometry::Point::new(self.pivot.x + shifted.x, self.pivot.y + shifted.y)
    }

    /// The axis-aligned bounding box of `rect`'s four transformed corners.
    pub fn apply_rect(&self, rect: elg_geometry::Rect) -> elg_geometry::Rect {
        if rect.is_empty() {
            let p = self.apply(elg_geometry::Point::new(rect.x, rect.y));

            return elg_geometry::Rect::new(p.x, p.y, 0.0, 0.0);
        }

        self.linear()
            .apply_rect(rect.translated(-self.pivot.x, -self.pivot.y))
            .translated(self.pivot.x, self.pivot.y)
    }

    /// The inverse transform about the same `pivot`, or `None` if singular or non-finite.
    pub fn invert(&self) -> Option<Self> {
        if !self.pivot.x.is_finite() || !self.pivot.y.is_finite() {
            return None;
        }

        self.linear()
            .invert()
            .map(|inv| Self::from_transform(inv, self.pivot))
    }

    /// Maps `point` back through the inverse of this transform, if invertible.
    pub fn invert_point(&self, point: elg_geometry::Point) -> Option<elg_geometry::Point> {
        self.invert().map(|inv| inv.apply(point))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::Point;

    #[test]
    fn a_quarter_turn_clockwise_sends_the_x_axis_to_the_y_axis() {
        let t = LayerTransform::rotate_scale(90.0, 1.0, 1.0, Point::new(0.0, 0.0));
        let p = t.apply(Point::new(1.0, 0.0));
        assert!(p.x.abs() < 1e-6 && (p.y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_pivot_stays_put_and_scale_grows_around_it() {
        let t = LayerTransform::rotate_scale(0.0, 2.0, 3.0, Point::new(10.0, 10.0));
        assert_eq!(t.apply(Point::new(10.0, 10.0)), Point::new(10.0, 10.0));
        assert_eq!(t.apply(Point::new(11.0, 11.0)), Point::new(12.0, 13.0));
    }

    #[test]
    fn skew_and_inversion_work_about_the_pivot() {
        let pivot = Point::new(10.0, 20.0);
        let skew = LayerTransform::skew(45.0, 0.0, pivot);

        assert_eq!(skew.apply(pivot), pivot);
        let shifted = skew.apply(Point::new(10.0, 30.0));
        assert!((shifted.x - 20.0).abs() < 1e-4 && (shifted.y - 30.0).abs() < 1e-4);

        let back = skew.invert_point(shifted).expect("invertible");
        assert!((back.x - 10.0).abs() < 1e-4 && (back.y - 30.0).abs() < 1e-4);

        let singular = LayerTransform::rotate_scale(0.0, 0.0, 1.0, pivot);
        assert!(singular.invert().is_none());
    }

    #[test]
    fn defaults() {
        assert_eq!(BlendMode::default(), BlendMode::Normal);
        let shadow = Shadow::default();
        assert_eq!((shadow.radius, shadow.color.a), (8.0, 0.33));
    }
}
