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

/// How many bytes of pixels of pictures are kept, unless the library is told otherwise: some
/// 350 emoji of 70 KB, more than are in sight at once. What is let go, the one used longest ago
/// first, is read again if it is asked for.
const DEFAULT_PICTURE_BUDGET: usize = 24 * 1024 * 1024;

/// What is known of the pictures of glyphs, by font and glyph: `None` for a glyph that has none.
pub(crate) struct BitmapCache {
    known: std::sync::Mutex<Known>,
}

impl Default for BitmapCache {
    fn default() -> Self {
        Self {
            known: std::sync::Mutex::new(Known {
                glyphs: std::collections::HashMap::new(),
                clock: 0,
                bytes: 0,
                budget: DEFAULT_PICTURE_BUDGET,
            }),
        }
    }
}

/// A picture, or none, and when it was used last.
type Remembered = (Option<Arc<BitmapGlyph>>, u64);

struct Known {
    glyphs: std::collections::HashMap<(FontId, u32), Remembered>,
    /// Counts the uses, to tell the one that was used longest ago.
    clock: u64,
    /// The bytes of pixels of the pictures kept, and the most that are.
    bytes: usize,
    budget: usize,
}

impl Known {
    fn size(picture: &Option<Arc<BitmapGlyph>>) -> usize {
        picture.as_ref().map_or(0, |picture| picture.rgba.len())
    }

    /// Lets go of the pictures used longest ago until what is kept fits the budget, though always
    /// keeping `newest`, however large.
    fn trim(&mut self, newest: (FontId, u32)) {
        while self.bytes > self.budget {
            let oldest = self
                .glyphs
                .iter()
                .filter(|(key, _)| **key != newest)
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| *key);
            let Some(oldest) = oldest else {
                break;
            };

            if let Some((picture, _)) = self.glyphs.remove(&oldest) {
                self.bytes -= Self::size(&picture);
            }
        }
    }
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
        let added = Known::size(&picture);

        if let Some((before, _)) = known.glyphs.insert(key, (picture, now)) {
            known.bytes -= Known::size(&before);
        }

        known.bytes += added;
        known.trim(key);
    }

    fn set_budget(&self, bytes: usize) {
        if let Ok(mut known) = self.known.lock() {
            known.budget = bytes;
            // Nothing is newest: what is over the budget goes, the oldest first, but not the last.
            let newest = known
                .glyphs
                .iter()
                .max_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| *key);

            if let Some(newest) = newest {
                known.trim(newest);
            }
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
    /// Sets how many bytes of pixels of pictures of glyphs are kept, instead of 24 MB. A picture is
    /// kept at least until another is used, however large it is.
    pub fn set_picture_budget(&self, bytes: usize) {
        self.bitmaps.set_budget(bytes);
    }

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
