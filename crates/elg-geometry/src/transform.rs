//! Two-dimensional affine transforms: translation, rotation, scale, skew, and composition.

use crate::{Point, Rect};

/// Maximum magnitude of a skew angle in degrees before clamping, keeping `tan` finite.
const MAX_SKEW_DEGREES: f32 = 89.9;

/// A 2D affine transform:
///
/// ```text
/// x' = a * x + c * y + tx
/// y' = b * x + d * y + ty
/// ```
///
/// Positive rotation angles turn clockwise on screen (y-down coordinates), matching
/// `rotation_effect`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform2D {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform2D {
    /// The transform that leaves every point unchanged.
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// The identity transform.
    pub const fn identity() -> Self {
        Self::IDENTITY
    }

    /// A transform from raw matrix components: `x' = a*x + c*y + tx`, `y' = b*x + d*y + ty`.
    pub const fn from_matrix(a: f32, b: f32, c: f32, d: f32, tx: f32, ty: f32) -> Self {
        Self { a, b, c, d, tx, ty }
    }

    /// Translates points by `(dx, dy)`.
    pub fn translation(dx: f32, dy: f32) -> Self {
        Self {
            tx: finite_or(dx, 0.0),
            ty: finite_or(dy, 0.0),
            ..Self::IDENTITY
        }
    }

    /// Rotates points clockwise on screen by `degrees`.
    pub fn rotation(degrees: f32) -> Self {
        let degrees = finite_or(degrees, 0.0);
        let (s, c) = degrees.to_radians().sin_cos();

        Self {
            a: c,
            b: s,
            c: -s,
            d: c,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// Scales points by `sx` horizontally and `sy` vertically.
    pub fn scale(sx: f32, sy: f32) -> Self {
        Self {
            a: finite_or(sx, 1.0),
            d: finite_or(sy, 1.0),
            ..Self::IDENTITY
        }
    }

    /// Scales points uniformly by `scale` on both axes.
    pub fn uniform_scale(scale: f32) -> Self {
        let s = finite_or(scale, 1.0);

        Self::scale(s, s)
    }

    /// Skews (shears) points by `x_degrees` along the X axis and `y_degrees` along the Y axis:
    /// `x' = x + tan(x_degrees) * y`, `y' = tan(y_degrees) * x + y`.
    ///
    /// Angles at or past ±90 degrees are clamped so the matrix stays finite.
    pub fn skew(x_degrees: f32, y_degrees: f32) -> Self {
        let kx = skew_tangent(x_degrees);
        let ky = skew_tangent(y_degrees);

        Self {
            a: 1.0,
            b: ky,
            c: kx,
            d: 1.0,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// Mirrors points horizontally across the Y axis.
    pub const fn flip_horizontal() -> Self {
        Self {
            a: -1.0,
            ..Self::IDENTITY
        }
    }

    /// Mirrors points vertically across the X axis.
    pub const fn flip_vertical() -> Self {
        Self {
            d: -1.0,
            ..Self::IDENTITY
        }
    }

    /// Applies `self` first, then `next` (`next * self`).
    pub fn then(self, next: Self) -> Self {
        Self {
            a: next.a * self.a + next.c * self.b,
            b: next.b * self.a + next.d * self.b,
            c: next.a * self.c + next.c * self.d,
            d: next.b * self.c + next.d * self.d,
            tx: next.a * self.tx + next.c * self.ty + next.tx,
            ty: next.b * self.tx + next.d * self.ty + next.ty,
        }
    }

    /// Applies `self`, then translates by `(dx, dy)`.
    pub fn translated(self, dx: f32, dy: f32) -> Self {
        self.then(Self::translation(dx, dy))
    }

    /// Applies `self`, then rotates clockwise by `degrees`.
    pub fn rotated(self, degrees: f32) -> Self {
        self.then(Self::rotation(degrees))
    }

    /// Applies `self`, then scales by `(sx, sy)`.
    pub fn scaled(self, sx: f32, sy: f32) -> Self {
        self.then(Self::scale(sx, sy))
    }

    /// Applies `self`, then skews by `(x_degrees, y_degrees)`.
    pub fn skewed(self, x_degrees: f32, y_degrees: f32) -> Self {
        self.then(Self::skew(x_degrees, y_degrees))
    }

    /// Whether every entry is finite.
    pub fn is_finite(self) -> bool {
        [self.a, self.b, self.c, self.d, self.tx, self.ty]
            .iter()
            .all(|v| v.is_finite())
    }

    /// Whether this is the exact identity transform.
    pub fn is_identity(self) -> bool {
        self == Self::IDENTITY
    }

    /// The determinant of the linear 2x2 part (`a * d - b * c`).
    pub fn determinant(self) -> f32 {
        self.a * self.d - self.b * self.c
    }

    /// The inverse transform, or `None` if this transform is singular or non-finite.
    pub fn invert(self) -> Option<Self> {
        if !self.is_finite() {
            return None;
        }

        let det = self.determinant();

        if !det.is_finite() || det.abs() <= 1e-12 {
            return None;
        }

        let inv = 1.0 / det;
        let a = self.d * inv;
        let b = -self.b * inv;
        let c = -self.c * inv;
        let d = self.a * inv;
        let tx = -(a * self.tx + c * self.ty);
        let ty = -(b * self.tx + d * self.ty);
        let result = Self { a, b, c, d, tx, ty };

        result.is_finite().then_some(result)
    }

    /// Transforms a single point.
    pub fn apply_point(self, point: Point) -> Point {
        Point::new(
            self.a * point.x + self.c * point.y + self.tx,
            self.b * point.x + self.d * point.y + self.ty,
        )
    }

    /// The axis-aligned bounding box of `rect`'s four transformed corners.
    pub fn apply_rect(self, rect: Rect) -> Rect {
        if rect.is_empty() {
            return Rect::default();
        }

        let corners = [
            self.apply_point(Point::new(rect.min_x(), rect.min_y())),
            self.apply_point(Point::new(rect.max_x(), rect.min_y())),
            self.apply_point(Point::new(rect.max_x(), rect.max_y())),
            self.apply_point(Point::new(rect.min_x(), rect.max_y())),
        ];
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        for corner in corners {
            min_x = min_x.min(corner.x);
            min_y = min_y.min(corner.y);
            max_x = max_x.max(corner.x);
            max_y = max_y.max(corner.y);
        }

        if ![min_x, min_y, max_x, max_y].iter().all(|v| v.is_finite()) {
            return Rect::default();
        }

        Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn skew_tangent(degrees: f32) -> f32 {
    if !degrees.is_finite() || degrees == 0.0 {
        return 0.0;
    }

    degrees
        .clamp(-MAX_SKEW_DEGREES, MAX_SKEW_DEGREES)
        .to_radians()
        .tan()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn rotation_skew_and_scale_map_basis_vectors_as_expected() {
        let rot = Transform2D::rotation(90.0);
        let p = rot.apply_point(Point::new(1.0, 0.0));

        assert!(near(p.x, 0.0) && near(p.y, 1.0));

        let skew = Transform2D::skew(45.0, 0.0);
        let p = skew.apply_point(Point::new(0.0, 10.0));

        assert!(near(p.x, 10.0) && near(p.y, 10.0));

        let skew_y = Transform2D::skew(0.0, 45.0);
        let p = skew_y.apply_point(Point::new(10.0, 0.0));

        assert!(near(p.x, 10.0) && near(p.y, 10.0));

        let flip = Transform2D::flip_horizontal();

        assert_eq!(
            flip.apply_point(Point::new(5.0, 3.0)),
            Point::new(-5.0, 3.0)
        );
    }

    #[test]
    fn then_applies_self_before_next() {
        let composed = Transform2D::translation(10.0, 0.0).scaled(2.0, 1.0);
        let p = composed.apply_point(Point::new(5.0, 0.0));

        // (5 + 10) * 2 = 30
        assert!(near(p.x, 30.0) && near(p.y, 0.0));

        let reversed = Transform2D::scale(2.0, 1.0).translated(10.0, 0.0);
        let p = reversed.apply_point(Point::new(5.0, 0.0));

        // 5 * 2 + 10 = 20
        assert!(near(p.x, 20.0) && near(p.y, 0.0));
    }

    #[test]
    fn invert_round_trips_points_and_rejects_singular_matrices() {
        let t = Transform2D::scale(2.0, 0.5)
            .skewed(20.0, -10.0)
            .rotated(35.0)
            .translated(12.0, -7.0);
        let inv = t.invert().expect("invertible");
        let original = Point::new(17.5, -4.25);
        let mapped = t.apply_point(original);
        let back = inv.apply_point(mapped);

        assert!(near(back.x, original.x) && near(back.y, original.y));

        assert!(Transform2D::scale(0.0, 1.0).invert().is_none());
        assert!(
            Transform2D::from_matrix(f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0)
                .invert()
                .is_none()
        );
    }

    #[test]
    fn extreme_and_non_finite_skew_angles_stay_finite() {
        let t = Transform2D::skew(90.0, f32::NAN);

        assert!(t.is_finite());
        assert_eq!(t.b, 0.0);
        assert!(t.c > 100.0);
    }

    #[test]
    fn apply_rect_returns_bounding_box_of_skewed_corners() {
        let rect = Rect::new(0.0, 0.0, 10.0, 20.0);
        let bounds = Transform2D::skew(45.0, 0.0).apply_rect(rect);

        assert!(near(bounds.x, 0.0));
        assert!(near(bounds.y, 0.0));
        assert!(near(bounds.width, 30.0));
        assert!(near(bounds.height, 20.0));
    }
}
