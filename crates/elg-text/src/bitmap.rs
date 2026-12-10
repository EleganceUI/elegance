//! Glyphs that a font draws as pictures: the colour emoji of Noto (CBDT with CBLC) and of Apple
//! (sbix), which have no outlines.
//!
//! The picture of a glyph is a PNG at the size of the strike the font has nearest to the largest,
//! and it is drawn scaled to the size of the text.

use crate::{FontId, FontLibrary};
use std::sync::Arc;
use ttf_parser::{GlyphId, RasterImageFormat};

/// The most pixels along a side that are read of a picture: fonts are not trusted.
const MAX_SIDE: u32 = 1024;

/// How many pictures are kept: a picture is some 70 KB, and a font has thousands. The one that was
/// used least long ago is let go first.
pub(crate) const PICTURES_KEPT: usize = 256;

/// What is known of the pictures of glyphs, by font and glyph: `None` for a glyph that has none.
#[derive(Default)]
pub(crate) struct BitmapCache {
    known: std::sync::Mutex<Known>,
}

/// A picture, or none, and when it was used last.
type Remembered = (Option<Arc<BitmapGlyph>>, u64);

#[derive(Default)]
struct Known {
    glyphs: std::collections::HashMap<(FontId, u32), Remembered>,
    /// Counts the uses, to tell the one that was used longest ago.
    clock: u64,
}

impl BitmapCache {
    fn get(&self, key: (FontId, u32)) -> Option<Option<Arc<BitmapGlyph>>> {
        let mut known = self.known.lock().ok()?;

        known.clock += 1;

        let now = known.clock;
        let (picture, used) = known.glyphs.get_mut(&key)?;

        *used = now;

        Some(picture.clone())
    }

    fn put(&self, key: (FontId, u32), picture: Option<Arc<BitmapGlyph>>) {
        let Ok(mut known) = self.known.lock() else {
            return;
        };

        known.clock += 1;

        let now = known.clock;

        known.glyphs.insert(key, (picture, now));

        while known.glyphs.len() > PICTURES_KEPT {
            let oldest = known
                .glyphs
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| *key);

            match oldest {
                Some(oldest) => known.glyphs.remove(&oldest),
                None => break,
            };
        }
    }

    /// How many glyphs are known.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.known.lock().map_or(0, |known| known.glyphs.len())
    }
}

/// The picture of a glyph, in straight-alpha sRGB pixels from the top row down, and where it goes
/// in ems from the pen.
#[derive(Debug, PartialEq)]
pub struct BitmapGlyph {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// The distance from the pen to the left edge, in ems.
    pub left: f32,
    /// The height of the bottom edge above the baseline, in ems.
    pub bottom: f32,
    /// The size of the picture in ems.
    pub em_width: f32,
    pub em_height: f32,
}

impl FontLibrary {
    /// The picture that draws `glyph` of `font`, or `None` when the font has none for it or it
    /// cannot be read. Read once, and kept.
    pub fn bitmap_glyph(&self, font: FontId, glyph: u32) -> Option<Arc<BitmapGlyph>> {
        let entry = self.fonts.get(font.0 as usize)?;

        if !entry.loaded()?.has_bitmaps {
            return None;
        }

        if let Some(known) = self.bitmaps.get((font, glyph)) {
            return known;
        }

        let made = self.read_bitmap_glyph(font, glyph).map(Arc::new);

        self.bitmaps.put((font, glyph), made.clone());

        made
    }

    fn read_bitmap_glyph(&self, font: FontId, glyph: u32) -> Option<BitmapGlyph> {
        let face = self.fonts.get(font.0 as usize)?.face()?;
        let id = GlyphId(u16::try_from(glyph).ok()?);
        let picture = face.glyph_raster_image(id, u16::MAX)?;

        if picture.format != RasterImageFormat::PNG || picture.pixels_per_em == 0 {
            return None;
        }

        let decoded = image::load_from_memory_with_format(picture.data, image::ImageFormat::Png)
            .ok()?
            .to_rgba8();
        let (width, height) = decoded.dimensions();

        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return None;
        }

        let per_em = f32::from(picture.pixels_per_em);

        Some(BitmapGlyph {
            width,
            height,
            rgba: decoded.into_raw(),
            left: f32::from(picture.x) / per_em,
            bottom: f32::from(picture.y) / per_em,
            em_width: width as f32 / per_em,
            em_height: height as f32 / per_em,
        })
    }
}
