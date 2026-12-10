//! Shaping: turning text into positioned glyphs.

use crate::{FontId, FontLibrary};

/// One shaped glyph. Distances are in points for the size the text was shaped at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedGlyph {
    /// The font the glyph is in: the one the text was shaped in, or a fallback.
    pub font: FontId,
    /// The glyph index in the font.
    pub glyph: u32,
    /// Byte offset in the text of the cluster this glyph belongs to.
    pub cluster: usize,
    /// How far the pen moves after this glyph.
    pub advance: f32,
    /// Offset of the glyph from the pen, to the right.
    pub x_offset: f32,
    /// Offset of the glyph from the pen, upward.
    pub y_offset: f32,
}

/// Text shaped in one font at one size.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedRun {
    pub font: FontId,
    /// The size in points.
    pub size: f32,
    /// The glyphs, in visual order.
    pub glyphs: Vec<ShapedGlyph>,
}

impl ShapedRun {
    /// The width of the run: the sum of its advances.
    pub fn width(&self) -> f32 {
        self.glyphs.iter().map(|g| g.advance).sum()
    }
}

impl FontLibrary {
    /// Shapes `text` in `font` at `size` points, with the font's default features (kerning and
    /// ligatures included). Returns `None` for an unknown font. Text the font has no glyph for
    /// shapes to glyph 0, the font's own "missing" glyph.
    pub fn shape(&self, font: FontId, text: &str, size: f32) -> Option<ShapedRun> {
        let entry = self.fonts.get(font.0 as usize)?;
        let loaded = entry.loaded()?;
        let face = rustybuzz::Face::from_slice(&loaded.data, entry.index)?;
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let shaped = rustybuzz::shape(&face, &[], buffer);
        let scale =
            if size.is_finite() { size.max(0.0) } else { 0.0 } / loaded.metrics.units_per_em;
        let glyphs = shaped
            .glyph_infos()
            .iter()
            .zip(shaped.glyph_positions())
            .map(|(info, position)| ShapedGlyph {
                font,
                glyph: info.glyph_id,
                cluster: info.cluster as usize,
                advance: position.x_advance as f32 * scale,
                x_offset: position.x_offset as f32 * scale,
                y_offset: position.y_offset as f32 * scale,
            })
            .collect();
        Some(ShapedRun { font, size, glyphs })
    }
}

impl FontLibrary {
    /// The box around a glyph's outline for text of `size` points, relative to the pen with the
    /// baseline at y = 0 and y growing downward: `(x, y, width, height)`. `None` for a glyph with no
    /// outline, such as a space, or an unknown font.
    pub fn ink_bounds(&self, font: FontId, glyph: u32, size: f32) -> Option<(f32, f32, f32, f32)> {
        let entry = self.fonts.get(font.0 as usize)?;
        let loaded = entry.loaded()?;
        let face = ttf_parser::Face::parse(&loaded.data, entry.index).ok()?;
        let bbox = face.glyph_bounding_box(ttf_parser::GlyphId(u16::try_from(glyph).ok()?))?;

        let scale = size / loaded.metrics.units_per_em;

        let left = f32::from(bbox.x_min) * scale;
        let top = -f32::from(bbox.y_max) * scale;
        let width = (f32::from(bbox.x_max) - f32::from(bbox.x_min)) * scale;
        let height = (f32::from(bbox.y_max) - f32::from(bbox.y_min)) * scale;

        Some((left, top, width, height))
    }
}
