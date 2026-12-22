//! 5-by-4 colour matrices: the colour filters.

use crate::Color;

/// A colour filter. Row `i` of the 4 by 5 matrix gives output channel `i` (r, g, b, a) as
/// `m[5i] r + m[5i+1] g + m[5i+2] b + m[5i+3] a + m[5i+4]`, on straight sRGB values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorMatrix(pub [f32; 20]);

const LUMA: [f32; 3] = [0.213, 0.715, 0.072];

fn unit(amount: f32) -> f32 {
    if amount.is_nan() {
        0.0
    } else {
        amount.clamp(0.0, 1.0)
    }
}

fn finite_or(value: f32, default: f32) -> f32 {
    if value.is_finite() { value } else { default }
}

impl ColorMatrix {
    /// Leaves colours as they are.
    pub const IDENTITY: Self = Self([
        1.0, 0.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 0.0, 1.0, 0.0,
    ]);

    /// Adds `amount` to each colour channel.
    pub fn brightness(amount: f32) -> Self {
        let amount = finite_or(amount, 0.0);
        let mut m = Self::IDENTITY.0;
        m[4] = amount;
        m[9] = amount;
        m[14] = amount;
        Self(m)
    }

    /// Scales colours around mid-gray by `amount`.
    pub fn contrast(amount: f32) -> Self {
        let amount = finite_or(amount, 1.0);
        let offset = 0.5 - 0.5 * amount;
        let mut m = Self::IDENTITY.0;
        m[0] = amount;
        m[6] = amount;
        m[12] = amount;
        m[4] = offset;
        m[9] = offset;
        m[14] = offset;
        Self(m)
    }

    /// Scales saturation: 1 leaves colours as they are, 0 is gray.
    pub fn saturation(s: f32) -> Self {
        let s = finite_or(s, 1.0);
        let mut m = Self::IDENTITY.0;
        for row in 0..3 {
            for (col, weight) in LUMA.iter().enumerate() {
                m[row * 5 + col] = weight * (1.0 - s) + if row == col { s } else { 0.0 };
            }
        }
        Self(m)
    }

    /// Mixes toward gray by `amount` (0 to 1).
    pub fn grayscale(amount: f32) -> Self {
        Self::saturation(1.0 - unit(amount))
    }

    /// Rotates hues by `degrees`.
    pub fn hue_rotation(degrees: f32) -> Self {
        let (s, c) = finite_or(degrees, 0.0).to_radians().sin_cos();
        Self([
            0.213 + c * 0.787 - s * 0.213,
            0.715 - c * 0.715 - s * 0.715,
            0.072 - c * 0.072 + s * 0.928,
            0.0,
            0.0,
            0.213 - c * 0.213 + s * 0.143,
            0.715 + c * 0.285 + s * 0.140,
            0.072 - c * 0.072 - s * 0.283,
            0.0,
            0.0,
            0.213 - c * 0.213 - s * 0.787,
            0.715 - c * 0.715 + s * 0.715,
            0.072 + c * 0.928 + s * 0.072,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
        ])
    }

    /// Mixes toward a sepia tone by `amount` (0 to 1).
    pub fn sepia(amount: f32) -> Self {
        let k = 1.0 - unit(amount);
        Self([
            0.393 + 0.607 * k,
            0.769 - 0.769 * k,
            0.189 - 0.189 * k,
            0.0,
            0.0,
            0.349 - 0.349 * k,
            0.686 + 0.314 * k,
            0.168 - 0.168 * k,
            0.0,
            0.0,
            0.272 - 0.272 * k,
            0.534 - 0.534 * k,
            0.131 + 0.869 * k,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
        ])
    }

    /// Mixes toward the inverted colours by `amount` (0 to 1).
    pub fn invert(amount: f32) -> Self {
        let a = unit(amount);
        let mut m = Self::IDENTITY.0;
        for i in 0..3 {
            m[i * 6] = 1.0 - 2.0 * a;
            m[i * 5 + 4] = a;
        }
        Self(m)
    }

    /// Multiplies each channel by the matching channel of `color`.
    pub fn multiply(color: Color) -> Self {
        let color = color.clamped();
        let mut m = Self::IDENTITY.0;
        m[0] = color.r;
        m[6] = color.g;
        m[12] = color.b;
        m[18] = color.a;
        Self(m)
    }

    /// Turns luminance into alpha and clears the colour.
    pub fn luminance_to_alpha() -> Self {
        let mut m = [0.0; 20];
        m[15] = 0.2125;
        m[16] = 0.7154;
        m[17] = 0.0721;
        Self(m)
    }

    /// Applies the filter to a straight sRGB colour; the result is limited to 0 to 1.
    pub fn apply(&self, c: Color) -> Color {
        let m = &self.0;
        let row = |i: usize| {
            m[i * 5] * c.r
                + m[i * 5 + 1] * c.g
                + m[i * 5 + 2] * c.b
                + m[i * 5 + 3] * c.a
                + m[i * 5 + 4]
        };
        Color::new(row(0), row(1), row(2), row(3)).clamped()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-4
            && (a.g - b.g).abs() < 1e-4
            && (a.b - b.b).abs() < 1e-4
            && (a.a - b.a).abs() < 1e-4
    }

    const SAMPLE: Color = Color::new(0.8, 0.4, 0.2, 0.9);

    #[test]
    fn identity_neutral_amounts_change_nothing() {
        for m in [
            ColorMatrix::IDENTITY,
            ColorMatrix::brightness(0.0),
            ColorMatrix::contrast(1.0),
            ColorMatrix::saturation(1.0),
            ColorMatrix::grayscale(0.0),
            ColorMatrix::hue_rotation(0.0),
            ColorMatrix::sepia(0.0),
            ColorMatrix::invert(0.0),
            ColorMatrix::multiply(Color::WHITE),
        ] {
            assert!(near(m.apply(SAMPLE), SAMPLE), "{m:?}");
        }
    }

    #[test]
    fn brightness_adds_and_contrast_pivots_on_mid_gray() {
        assert!(near(
            ColorMatrix::brightness(0.1).apply(SAMPLE),
            Color::new(0.9, 0.5, 0.3, 0.9)
        ));
        let gray = Color::new(0.5, 0.5, 0.5, 1.0);
        assert!(near(ColorMatrix::contrast(3.0).apply(gray), gray));
        assert!(near(
            ColorMatrix::contrast(2.0).apply(Color::new(0.75, 0.25, 0.5, 1.0)),
            Color::new(1.0, 0.0, 0.5, 1.0)
        ));
    }

    #[test]
    fn full_grayscale_gives_the_luma_in_every_channel() {
        let out = ColorMatrix::grayscale(1.0).apply(SAMPLE);
        let luma = 0.213 * 0.8 + 0.715 * 0.4 + 0.072 * 0.2;
        assert!(near(out, Color::new(luma, luma, luma, 0.9)));
    }

    #[test]
    fn full_invert_flips_colours_and_keeps_alpha() {
        assert!(near(
            ColorMatrix::invert(1.0).apply(SAMPLE),
            Color::new(0.2, 0.6, 0.8, 0.9)
        ));
    }

    #[test]
    fn hue_rotation_by_a_full_turn_is_the_identity_and_keeps_gray() {
        assert!(near(ColorMatrix::hue_rotation(360.0).apply(SAMPLE), SAMPLE));
        let gray = Color::new(0.4, 0.4, 0.4, 1.0);
        assert!(near(ColorMatrix::hue_rotation(90.0).apply(gray), gray));
    }

    #[test]
    fn multiply_and_luminance_to_alpha() {
        let out = ColorMatrix::multiply(Color::new(0.5, 1.0, 0.0, 0.5)).apply(SAMPLE);
        assert!(near(out, Color::new(0.4, 0.4, 0.0, 0.45)));
        let out = ColorMatrix::luminance_to_alpha().apply(Color::WHITE);
        assert!(near(out, Color::new(0.0, 0.0, 0.0, 1.0)));
    }

    #[test]
    fn out_of_range_amounts_and_nan_stay_in_range() {
        for m in [
            ColorMatrix::grayscale(f32::NAN),
            ColorMatrix::sepia(9.0),
            ColorMatrix::invert(-3.0),
            ColorMatrix::brightness(f32::NAN),
            ColorMatrix::brightness(f32::INFINITY),
            ColorMatrix::contrast(f32::NAN),
            ColorMatrix::contrast(f32::NEG_INFINITY),
            ColorMatrix::saturation(f32::NAN),
            ColorMatrix::saturation(f32::INFINITY),
            ColorMatrix::hue_rotation(f32::NAN),
            ColorMatrix::hue_rotation(f32::INFINITY),
            ColorMatrix::multiply(Color::new(f32::NAN, f32::INFINITY, -1.0, f32::NEG_INFINITY)),
        ] {
            assert!(
                m.0.iter().all(|v| v.is_finite()),
                "non-finite matrix: {m:?}"
            );
            let c = m.apply(SAMPLE);
            assert!([c.r, c.g, c.b, c.a].iter().all(|v| (0.0..=1.0).contains(v)));
        }
    }
}
