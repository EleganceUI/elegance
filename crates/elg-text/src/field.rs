//! Glyph distance fields: signed distances to a glyph's outline as an RGBA8 image, from which text
//! of any size is drawn sharp.

use crate::{FontId, FontLibrary};
use fdsm::bezier::scanline::FillRule;
use fdsm::generate::{generate_mtsdf, generate_sdf};
use fdsm::render::{correct_sign_mtsdf, correct_sign_sdf};
use fdsm::shape::{Contour, Shape};
use fdsm::transform::Transform as _;
use image::{ImageBuffer, Luma, Rgba};
use nalgebra::{Affine2, Similarity2, Vector2};

/// The em size, in pixels, glyph fields are generated at.
pub const FIELD_EM_PIXELS: f32 = 48.0;
/// The distance the field covers, in field pixels: half of it inside the outline, half outside.
pub const FIELD_RANGE: f32 = 6.0;
/// Empty pixels kept around the outline so the field's edges are not cut off.
pub const FIELD_PADDING: f32 = FIELD_RANGE / 2.0 + 1.0;

/// How a font is used, which decides the kind of field its glyphs get.
///
/// The kind depends only on the role a font was registered for, never on which role came first for
/// the same file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FieldKind {
    /// Text: three channels whose median is the distance (sharp corners), and the true distance in
    /// alpha.
    Multi,
    /// Icons and colour layers: the true distance in all four channels.
    Single,
}

/// The distance field of one glyph.
///
/// The median of the first three channels is the signed distance to the outline, 128 on it and
/// more inside. The image starts at the top.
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

/// The largest side of a glyph field, in pixels (bounded below `atlas::MAX_SIDE = 2048` so a
/// crafted font cannot trigger a multi-second rasterization that the atlas unconditionally rejects).
pub(crate) const MAX_FIELD_SIDE: u32 = 1024;

/// Where a glyph's outline sits in its field: its size in font units and the scale and offset that
/// take font units to field pixels.
struct Placement {
    width: u32,
    height: u32,
    scale: f64,
    shift: Vector2<f64>,
    x_min: f64,
    y_min: f64,
}

impl Placement {
    fn new(bbox: ttf_parser::Rect, units_per_em: f64) -> Option<Self> {
        if !units_per_em.is_finite() || units_per_em <= 0.0 {
            return None;
        }

        let (x_min, y_min) = (f64::from(bbox.x_min), f64::from(bbox.y_min));
        let (x_max, y_max) = (f64::from(bbox.x_max), f64::from(bbox.y_max));

        if x_max <= x_min || y_max <= y_min {
            return None;
        }

        let scale = f64::from(FIELD_EM_PIXELS) / units_per_em;
        let pad = f64::from(FIELD_PADDING);
        let raw_w = ((x_max - x_min) * scale + 2.0 * pad).ceil();
        let raw_h = ((y_max - y_min) * scale + 2.0 * pad).ceil();

        if !raw_w.is_finite()
            || !raw_h.is_finite()
            || raw_w <= 0.0
            || raw_h <= 0.0
            || raw_w > f64::from(MAX_FIELD_SIDE)
            || raw_h > f64::from(MAX_FIELD_SIDE)
        {
            return None;
        }

        let width = raw_w as u32;
        let height = raw_h as u32;

        Some(Self {
            width,
            height,
            scale,
            shift: Vector2::new(pad - x_min * scale, pad - y_min * scale),
            x_min,
            y_min,
        })
    }

    fn transform(&self) -> Affine2<f64> {
        nalgebra::convert(Similarity2::new(self.shift, 0.0, self.scale))
    }
}

/// Flips rows, because the generator puts y = 0 at the bottom of the glyph and images start at
/// the top.
fn flip_rows(raw: &[u8], width: u32, height: u32) -> Vec<u8> {
    let row = width as usize * 4;
    let mut flipped = vec![0_u8; row * height as usize];

    for (y, source) in raw.chunks_exact(row).enumerate() {
        let target = (height as usize - 1 - y) * row;

        flipped[target..target + row].copy_from_slice(source);
    }

    flipped
}

/// A multi-channel field with the true distance in alpha.
fn multi_channel(shape: Shape<Contour>, place: &Placement) -> Vec<u8> {
    let colored = Shape::edge_coloring_simple(shape, 0.03, 0x5eed_f00d);
    let prepared = colored.prepare();

    let mut field: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(place.width, place.height);

    generate_mtsdf(&prepared, f64::from(FIELD_RANGE), &mut field);
    correct_sign_mtsdf(&mut field, &prepared, FillRule::Nonzero);

    flip_rows(field.as_raw(), place.width, place.height)
}

/// A single-channel field, expanded directly into RGBA in flipped row order.
fn single_channel(shape: &Shape<Contour>, place: &Placement) -> Vec<u8> {
    let prepared = shape.prepare();

    let mut field: ImageBuffer<Luma<u8>, Vec<u8>> = ImageBuffer::new(place.width, place.height);

    generate_sdf(&prepared, f64::from(FIELD_RANGE), &mut field);
    correct_sign_sdf(&mut field, &prepared, FillRule::Nonzero);

    let width = place.width as usize;
    let height = place.height as usize;
    let mut flipped = vec![0_u8; width * height * 4];

    for (y, source) in field.as_raw().chunks_exact(width).enumerate() {
        let row = &mut flipped[(height - 1 - y) * width * 4..(height - y) * width * 4];
        for (x, &distance) in source.iter().enumerate() {
            row[x * 4..x * 4 + 4].copy_from_slice(&[distance; 4]);
        }
    }

    flipped
}

impl FontLibrary {
    /// Makes the distance field of `glyph` in `font`, or `None` for a glyph with no outline (a
    /// space), an unknown font or an unreadable glyph.
    pub fn glyph_field(&self, font: FontId, glyph: u32, kind: FieldKind) -> Option<GlyphField> {
        let entry = self.fonts.get(font.0 as usize)?;
        let loaded = entry.loaded()?;
        let face = entry.face()?;
        let id = ttf_parser::GlyphId(u16::try_from(glyph).ok()?);

        let bbox = face.glyph_bounding_box(id)?;
        let place = Placement::new(bbox, f64::from(loaded.metrics.units_per_em))?;

        let mut shape = fdsm_ttf_parser::load_shape_from_face(face, id)?;
        shape.transform(&place.transform());

        let rgba = match kind {
            FieldKind::Multi => multi_channel(shape, &place),
            FieldKind::Single => single_channel(&shape, &place),
        };

        let em = FIELD_EM_PIXELS;
        let pad = f64::from(FIELD_PADDING);

        Some(GlyphField {
            width: place.width,
            height: place.height,
            rgba,
            left: (place.x_min * place.scale - pad) as f32 / em,
            // The image's bottom edge is pinned `pad` below the outline, so any slack from rounding
            // the height up is above the outline: the top is measured up from the bottom.
            top: (place.y_min * place.scale - pad + f64::from(place.height)) as f32 / em,
        })
    }
}
