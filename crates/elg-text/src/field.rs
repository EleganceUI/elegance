//! Glyph distance fields: a multi-channel signed distance field plus the true distance, as an
//! RGBA8 image per glyph, from which text of any size is drawn sharp.

use crate::{FontId, FontLibrary};
use fdsm::bezier::scanline::FillRule;
use fdsm::generate::generate_mtsdf;
use fdsm::render::correct_sign_mtsdf;
use fdsm::shape::Shape;
use fdsm::transform::Transform as _;
use image::{ImageBuffer, Rgba};
use nalgebra::{Affine2, Similarity2, Vector2};

/// The em size, in pixels, glyph fields are generated at.
pub const FIELD_EM_PIXELS: f32 = 48.0;
/// The distance the field covers, in field pixels: half of it inside the outline, half outside.
pub const FIELD_RANGE: f32 = 6.0;
/// Empty pixels kept around the outline so the field's edges are not cut off.
pub const FIELD_PADDING: f32 = FIELD_RANGE / 2.0 + 1.0;

/// The distance field of one glyph.
///
/// Each pixel holds four 8-bit channels: three whose median is the signed distance to the outline
/// (128 on the outline, more inside) and the true single-channel distance in alpha. The image
/// starts at the top.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphField {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, rows from the top.
    pub rgba: Vec<u8>,
    /// How far the image's left edge is to the right of the pen, in ems.
    pub left: f32,
    /// How far the image's top edge is above the baseline, in ems.
    pub top: f32,
}

impl GlyphField {
    /// The image's rectangle for text of `size` points whose pen is at the origin and whose
    /// baseline is at y = 0, y growing downward: `(x, y, width, height)`.
    pub fn quad(&self, size: f32) -> (f32, f32, f32, f32) {
        let per_pixel = size / FIELD_EM_PIXELS;
        (
            self.left * size,
            -self.top * size,
            self.width as f32 * per_pixel,
            self.height as f32 * per_pixel,
        )
    }
}

impl FontLibrary {
    /// Makes the distance field of `glyph` in `font`, or `None` for a glyph with no outline (a
    /// space), an unknown font or an unreadable glyph.
    pub fn glyph_field(&self, font: FontId, glyph: u32) -> Option<GlyphField> {
        let entry = self.fonts.get(font.0 as usize)?;
        let face = ttf_parser::Face::parse(&entry.data, entry.index).ok()?;
        let id = ttf_parser::GlyphId(u16::try_from(glyph).ok()?);
        let bbox = face.glyph_bounding_box(id)?;
        let upm = f64::from(entry.metrics.units_per_em);
        let scale = f64::from(FIELD_EM_PIXELS) / upm;
        let pad = f64::from(FIELD_PADDING);
        let (x_min, y_min) = (f64::from(bbox.x_min), f64::from(bbox.y_min));
        let (w, h) = (
            (f64::from(bbox.x_max) - x_min) * scale + 2.0 * pad,
            (f64::from(bbox.y_max) - y_min) * scale + 2.0 * pad,
        );
        let (width, height) = (w.ceil() as u32, h.ceil() as u32);
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return None;
        }
        let mut shape = fdsm_ttf_parser::load_shape_from_face(&face, id)?;
        shape.transform(&nalgebra::convert::<_, Affine2<f64>>(Similarity2::new(
            Vector2::new(pad - x_min * scale, pad - y_min * scale),
            0.0,
            scale,
        )));
        let colored = Shape::edge_coloring_simple(shape, 0.03, 0x5eed_f00d);
        let prepared = colored.prepare();
        let mut field: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(width, height);
        generate_mtsdf(&prepared, f64::from(FIELD_RANGE), &mut field);
        correct_sign_mtsdf(&mut field, &prepared, FillRule::Nonzero);
        // The generator puts y = 0 at the bottom of the glyph; the image starts at the top.
        let row = width as usize * 4;
        let mut rgba = vec![0_u8; row * height as usize];
        for (y, source) in field.as_raw().chunks_exact(row).enumerate() {
            let target = (height as usize - 1 - y) * row;
            rgba[target..target + row].copy_from_slice(source);
        }
        let em = FIELD_EM_PIXELS;
        Some(GlyphField {
            width,
            height,
            rgba,
            left: (x_min * scale - pad) as f32 / em,
            top: ((f64::from(bbox.y_max)) * scale + pad) as f32 / em,
        })
    }
}
