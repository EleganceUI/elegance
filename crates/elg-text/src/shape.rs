//! Shaping: turning text into positioned glyphs.

use crate::{FontId, FontLibrary};

/// An OpenType font feature tag and value passed to shaping (such as `tnum = 1` for tabular digits).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontFeature {
    /// Four-byte ASCII OpenType feature tag (for example `*b"tnum"` or `*b"liga"`).
    pub tag: [u8; 4],
    /// Feature value: `0` disables the feature, `1` enables it, and higher values pick alternates.
    pub value: u32,
}

impl FontFeature {
    /// Tabular (monospaced) figures (`tnum = 1`).
    pub const TABULAR_FIGURES: Self = Self::on(*b"tnum");
    /// Proportional figures (`pnum = 1`).
    pub const PROPORTIONAL_FIGURES: Self = Self::on(*b"pnum");
    /// Oldstyle figures (`onum = 1`).
    pub const OLDSTYLE_FIGURES: Self = Self::on(*b"onum");
    /// Lining figures (`lnum = 1`).
    pub const LINING_FIGURES: Self = Self::on(*b"lnum");
    /// Slashed zero (`zero = 1`).
    pub const SLASHED_ZERO: Self = Self::on(*b"zero");
    /// Small capitals (`smcp = 1`).
    pub const SMALL_CAPS: Self = Self::on(*b"smcp");
    /// Standard ligatures enabled (`liga = 1`).
    pub const LIGATURES: Self = Self::on(*b"liga");
    /// Standard ligatures disabled (`liga = 0`).
    pub const NO_LIGATURES: Self = Self::off(*b"liga");
    /// Discretionary ligatures (`dlig = 1`).
    pub const DISCRETIONARY_LIGATURES: Self = Self::on(*b"dlig");
    /// Contextual alternates (`calt = 1`).
    pub const CONTEXTUAL_ALTERNATES: Self = Self::on(*b"calt");
    /// Diagonal fractions (`frac = 1`).
    pub const FRACTIONS: Self = Self::on(*b"frac");

    /// Creates a feature with `tag` and `value`.
    pub const fn new(tag: [u8; 4], value: u32) -> Self {
        Self { tag, value }
    }

    /// Enables `tag` (`value = 1`).
    pub const fn on(tag: [u8; 4]) -> Self {
        Self { tag, value: 1 }
    }

    /// Disables `tag` (`value = 0`).
    pub const fn off(tag: [u8; 4]) -> Self {
        Self { tag, value: 0 }
    }

    /// Parses a four-character ASCII OpenType tag with `value`. Returns `None` if `tag` is not
    /// four ASCII bytes.
    pub fn from_tag(tag: &str, value: u32) -> Option<Self> {
        let bytes: [u8; 4] = tag.as_bytes().try_into().ok()?;
        if !bytes.iter().all(u8::is_ascii) {
            return None;
        }

        Some(Self { tag: bytes, value })
    }

    /// Stylistic set `ss01` through `ss20` enabled. Returns `None` outside `1..=20`.
    pub const fn stylistic_set(index: u8) -> Option<Self> {
        if index < 1 || index > 20 {
            return None;
        }

        let tens = b'0' + (index / 10);
        let ones = b'0' + (index % 10);

        Some(Self::on([b's', b's', tens, ones]))
    }

    fn to_rustybuzz(self) -> rustybuzz::Feature {
        rustybuzz::Feature::new(ttf_parser::Tag::from_bytes(&self.tag), self.value, ..)
    }
}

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
        self.shape_with_direction(font, text, size, None, &[])
    }

    /// Shapes `text` in `font` at `size` points with explicit OpenType `features`.
    pub fn shape_with_features(
        &self,
        font: FontId,
        text: &str,
        size: f32,
        features: &[FontFeature],
    ) -> Option<ShapedRun> {
        self.shape_with_direction(font, text, size, None, features)
    }

    pub(crate) fn shape_with_direction(
        &self,
        font: FontId,
        text: &str,
        size: f32,
        direction: Option<rustybuzz::Direction>,
        features: &[FontFeature],
    ) -> Option<ShapedRun> {
        let entry = self.fonts.get(font.0 as usize)?;
        let loaded = entry.loaded()?;
        let face = entry.shaping_face()?;
        let size = crate::font::sane_size(size);
        let scale = size / loaded.metrics.units_per_em;
        let rb_features: Vec<rustybuzz::Feature> = features
            .iter()
            .copied()
            .map(FontFeature::to_rustybuzz)
            .collect();

        if !text.contains('\t') {
            let glyphs = shape_segment(face, font, text, 0, scale, direction, &rb_features);
            return Some(ShapedRun { font, size, glyphs });
        }

        // Tabs rarely have a glyph in fonts (causing `.notdef` tofu and wasted fallback lookups);
        // split around `'\t'` and emit a 4-space-wide whitespace glyph instead.
        let space_id = face.glyph_index(' ');
        let space_glyph = space_id.map_or(0, |g| u32::from(g.0));
        let space_advance = space_id
            .and_then(|g| face.glyph_hor_advance(g))
            .map_or(loaded.metrics.units_per_em * 0.25, f32::from);
        let tab_advance = space_advance * 4.0 * scale;

        let mut glyphs = Vec::new();
        let mut start = 0;

        for (tab_at, _) in text.match_indices('\t') {
            if tab_at > start {
                glyphs.extend(shape_segment(
                    face,
                    font,
                    &text[start..tab_at],
                    start,
                    scale,
                    direction,
                    &rb_features,
                ));
            }
            glyphs.push(ShapedGlyph {
                font,
                glyph: space_glyph,
                cluster: tab_at,
                advance: tab_advance,
                x_offset: 0.0,
                y_offset: 0.0,
            });
            start = tab_at + 1;
        }

        if start < text.len() {
            glyphs.extend(shape_segment(
                face,
                font,
                &text[start..],
                start,
                scale,
                direction,
                &rb_features,
            ));
        }

        Some(ShapedRun { font, size, glyphs })
    }
}

fn shape_segment(
    face: &rustybuzz::Face<'_>,
    font: FontId,
    text: &str,
    base_cluster: usize,
    scale: f32,
    direction: Option<rustybuzz::Direction>,
    features: &[rustybuzz::Feature],
) -> Vec<ShapedGlyph> {
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    if let Some(dir) = direction {
        buffer.set_direction(dir);
    }
    buffer.guess_segment_properties();
    let shaped = rustybuzz::shape(face, features, buffer);
    shaped
        .glyph_infos()
        .iter()
        .zip(shaped.glyph_positions())
        .map(|(info, position)| ShapedGlyph {
            font,
            glyph: info.glyph_id,
            cluster: base_cluster + info.cluster as usize,
            advance: position.x_advance as f32 * scale,
            x_offset: position.x_offset as f32 * scale,
            y_offset: position.y_offset as f32 * scale,
        })
        .collect()
}

impl FontLibrary {
    /// The box around a glyph's outline for text of `size` points, relative to the pen with the
    /// baseline at y = 0 and y growing downward: `(x, y, width, height)`. `None` for a glyph with no
    /// outline, such as a space, or an unknown font.
    pub fn ink_bounds(&self, font: FontId, glyph: u32, size: f32) -> Option<(f32, f32, f32, f32)> {
        let entry = self.fonts.get(font.0 as usize)?;
        let loaded = entry.loaded()?;
        let glyph = u16::try_from(glyph).ok()?;
        let bbox = self.ink.get(self.epoch(), (font.0, glyph), || {
            let bbox = entry
                .face()?
                .glyph_bounding_box(ttf_parser::GlyphId(glyph))?;

            Some([bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max])
        })?;

        let scale = crate::font::sane_size(size) / loaded.metrics.units_per_em;
        let [x_min, y_min, x_max, y_max] = bbox.map(f32::from);

        let left = x_min * scale;
        let top = -y_max * scale;
        let width = (x_max - x_min) * scale;
        let height = (y_max - y_min) * scale;

        Some((left, top, width, height))
    }
}

/// The boxes around glyphs' outlines in font units (`x_min`, `y_min`, `x_max`, `y_max`), by font and glyph.
/// Reading one parses the font and its outline, and a frame asks for the box of every glyph it draws, so
/// they are kept. Glyphs with no outline (spaces) are kept as that.
///
/// What the library knows of a font changes when a face gets its data or its outlines, which the
/// library's epoch counts: the boxes of an older epoch are dropped.
#[derive(Default)]
pub(crate) struct InkMemo {
    kept: std::sync::Mutex<InkKept>,
}

#[derive(Default)]
struct InkKept {
    epoch: u64,
    boxes: std::collections::HashMap<(u64, u16), Option<[i16; 4]>>,
}

impl InkMemo {
    /// The box of `key`, made by `make` when it is not kept for this `epoch`.
    pub(crate) fn get(
        &self,
        epoch: u64,
        key: (u64, u16),
        make: impl FnOnce() -> Option<[i16; 4]>,
    ) -> Option<[i16; 4]> {
        let Ok(mut kept) = self.kept.lock() else {
            return make();
        };

        if kept.epoch != epoch {
            kept.epoch = epoch;
            kept.boxes.clear();
        }

        if let Some(found) = kept.boxes.get(&key) {
            return *found;
        }

        let made = make();

        if kept.boxes.len() >= 32_768 {
            kept.boxes.clear();
        }
        kept.boxes.insert(key, made);

        made
    }
}
