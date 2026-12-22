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
/// 350 emoji of 70 KB, more than are in sight at once.
const DEFAULT_PICTURE_BUDGET: usize = 24 * 1024 * 1024;

/// What is known of the pictures of glyphs, by font and glyph: `None` for a glyph that has none.
pub(crate) type BitmapCache = crate::cache::ByteLru<BitmapGlyph, DEFAULT_PICTURE_BUDGET>;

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
        let bytes = made.as_ref().map_or(0, |picture| picture.rgba.len());

        self.bitmaps.put((font, glyph), made.clone(), bytes);

        made
    }

    fn read_bitmap_glyph(&self, font: FontId, glyph: u32) -> Option<BitmapGlyph> {
        let face = self.fonts.get(font.0 as usize)?.face()?;
        let id = GlyphId(u16::try_from(glyph).ok()?);
        let picture = face.glyph_raster_image(id, u16::MAX)?;

        if picture.format != RasterImageFormat::PNG || picture.pixels_per_em == 0 {
            return None;
        }

        let mut reader = image::ImageReader::with_format(
            std::io::Cursor::new(picture.data),
            image::ImageFormat::Png,
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_SIDE);
        limits.max_image_height = Some(MAX_SIDE);
        limits.max_alloc = Some(u64::from(MAX_SIDE) * u64::from(MAX_SIDE) * 8);
        reader.limits(limits);

        let decoded = reader.decode().ok()?.to_rgba8();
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
