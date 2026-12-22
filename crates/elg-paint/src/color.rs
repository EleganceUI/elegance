//! Colours and the colour-space conversions the renderer needs.

use elg_animation::Interpolate;

/// Converts an sRGB-encoded channel (0 to 1) to linear light.
pub fn srgb_to_linear(c: f32) -> f32 {
    if !c.is_finite() {
        return 0.0;
    }
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts a linear-light channel (0 to 1) to its sRGB encoding.
pub fn linear_to_srgb(c: f32) -> f32 {
    if !c.is_finite() {
        return 0.0;
    }
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// A colour in sRGB with straight (not premultiplied) alpha. Channels are 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    /// Red.
    pub r: f32,
    /// Green.
    pub g: f32,
    /// Blue.
    pub b: f32,
    /// Opacity.
    pub a: f32,
}

impl Color {
    /// Fully transparent.
    pub const CLEAR: Self = Self::new(0.0, 0.0, 0.0, 0.0);
    /// Opaque black.
    pub const BLACK: Self = Self::rgb(0.0, 0.0, 0.0);
    /// Opaque white.
    pub const WHITE: Self = Self::rgb(1.0, 1.0, 1.0);

    /// A colour from all four channels.
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// An opaque colour.
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self::new(r, g, b, 1.0)
    }

    /// An opaque colour from `0xRRGGBB`.
    pub fn hex(rgb: u32) -> Self {
        let channel = |shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0;
        Self::rgb(channel(16), channel(8), channel(0))
    }

    /// A colour from `0xRRGGBB` and an opacity.
    pub fn hex_with_alpha(rgb: u32, alpha: f32) -> Self {
        Self::hex(rgb).with_alpha(alpha)
    }

    /// The same colour with its opacity replaced.
    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// The same colour with its opacity multiplied by `factor`.
    pub fn with_opacity(self, factor: f32) -> Self {
        Self {
            a: self.a * factor,
            ..self
        }
    }

    /// Blends toward `other` by `t`, channel by channel in sRGB, alpha included.
    pub fn mix(self, other: Color, t: f32) -> Color {
        Color::new(
            self.r + (other.r - self.r) * t,
            self.g + (other.g - self.g) * t,
            self.b + (other.b - self.b) * t,
            self.a + (other.a - self.a) * t,
        )
    }

    /// `[r, g, b, a]` in linear light with the colour channels multiplied by alpha. This is what
    /// the renderer blends with.
    pub fn to_linear_premultiplied(self) -> [f32; 4] {
        let a = if self.a.is_finite() {
            self.a.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if a <= 0.0 {
            return [0.0; 4];
        }
        [
            srgb_to_linear(self.r) * a,
            srgb_to_linear(self.g) * a,
            srgb_to_linear(self.b) * a,
            a,
        ]
    }

    /// The colour channels multiplied by alpha, still sRGB-encoded.
    pub fn premultiplied_srgb(self) -> [f32; 4] {
        let a = if self.a.is_finite() {
            self.a.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if a <= 0.0 {
            return [0.0; 4];
        }
        let ch = |v: f32| if v.is_finite() { v * a } else { 0.0 };
        [ch(self.r), ch(self.g), ch(self.b), a]
    }

    /// The same colour with every channel limited to 0 to 1 and NaN counted as 0.
    pub fn clamped(self) -> Color {
        let c = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        Color::new(c(self.r), c(self.g), c(self.b), c(self.a))
    }
}

impl Interpolate for Color {
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        self.mix(*to, t as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_round_trips_and_has_the_known_midpoint() {
        for i in 0..=20 {
            let c = i as f32 / 20.0;
            assert!((linear_to_srgb(srgb_to_linear(c)) - c).abs() < 1e-5);
        }
        assert!((srgb_to_linear(0.5) - 0.214_041).abs() < 1e-5);
        assert_eq!((srgb_to_linear(0.0), srgb_to_linear(1.0)), (0.0, 1.0));
    }

    #[test]
    fn premultiplied_linear_scales_the_decoded_channels_by_alpha() {
        let [r, g, b, a] = Color::new(0.5, 1.0, 0.0, 0.5).to_linear_premultiplied();
        assert!((r - 0.107_02).abs() < 1e-4 && (g - 0.5).abs() < 1e-6 && b == 0.0 && a == 0.5);
    }

    #[test]
    fn mix_and_interpolate_work_in_srgb_including_alpha() {
        let mid = Color::BLACK.mix(Color::CLEAR.with_alpha(0.0), 0.5);
        assert_eq!((mid.r, mid.a), (0.0, 0.5));
        assert_eq!(Color::WHITE.interpolate(&Color::BLACK, 0.25).r, 0.75);
    }

    #[test]
    fn hex_and_opacity() {
        let c = Color::hex(0xFF8000);
        assert_eq!((c.r, c.a), (1.0, 1.0));
        assert!((c.g - 128.0 / 255.0).abs() < 1e-6 && c.b == 0.0);
        assert_eq!(c.with_opacity(0.5).with_opacity(0.5).a, 0.25);
    }

    #[test]
    fn clamping_removes_nan_and_out_of_range_channels() {
        let c = Color::new(f32::NAN, 2.0, -1.0, 0.5).clamped();
        assert_eq!((c.r, c.g, c.b, c.a), (0.0, 1.0, 0.0, 0.5));
    }

    #[test]
    fn a_colour_from_hex_takes_an_opacity_of_its_own() {
        let c = Color::hex_with_alpha(0x0000FF, 0.25);

        assert_eq!((c.r, c.g, c.b, c.a), (0.0, 0.0, 1.0, 0.25));
    }

    #[test]
    fn non_finite_and_out_of_range_alpha_do_not_leak_nan_into_premultiplied_colours() {
        assert_eq!(
            Color::new(0.5, 0.5, 0.5, f32::NAN).to_linear_premultiplied(),
            [0.0; 4]
        );
        assert_eq!(
            Color::new(f32::NAN, f32::INFINITY, 1.0, 1.0).to_linear_premultiplied(),
            [0.0, 0.0, 1.0, 1.0]
        );
        assert_eq!(
            Color::new(1.0, 0.5, 0.0, 2.0).premultiplied_srgb(),
            [1.0, 0.5, 0.0, 1.0]
        );
        assert_eq!(
            Color::new(1.0, 0.5, 0.0, f32::NAN).premultiplied_srgb(),
            [0.0; 4]
        );
    }
}
