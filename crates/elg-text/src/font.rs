//! Fonts: registering them, finding one by family and weight, and their metrics.

use elg_core::Error;
use std::sync::Arc;

/// Identifies a registered font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub u64);

/// How heavy a font is, on the usual 100 to 900 scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Weight(pub u16);

impl Weight {
    /// Thin, 100.
    pub const THIN: Self = Self(100);
    /// Light, 300.
    pub const LIGHT: Self = Self(300);
    /// Regular, 400.
    pub const REGULAR: Self = Self(400);
    /// Medium, 500.
    pub const MEDIUM: Self = Self(500);
    /// Semibold, 600.
    pub const SEMIBOLD: Self = Self(600);
    /// Bold, 700.
    pub const BOLD: Self = Self(700);
    /// Black, 900.
    pub const BLACK: Self = Self(900);
}

/// What a registered font is called and how it looks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontDescription {
    /// The family name, compared without regard to case.
    pub family: String,
    /// The weight of this face.
    pub weight: Weight,
    /// Whether this face is italic.
    pub italic: bool,
}

/// Vertical metrics of a font, as fractions of the em.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Distance from the baseline up to the top of the line, positive.
    pub ascent: f32,
    /// Distance from the baseline down to the bottom of the line, positive.
    pub descent: f32,
    /// Extra space between lines.
    pub line_gap: f32,
    /// Font units per em.
    pub units_per_em: f32,
}

impl Metrics {
    /// The distance between two lines of text of `size`: ascent plus descent plus the line gap.
    pub fn line_height(&self, size: f32) -> f32 {
        (self.ascent + self.descent + self.line_gap) * size
    }
}

pub(crate) struct FontEntry {
    pub(crate) description: FontDescription,
    pub(crate) data: Arc<[u8]>,
    pub(crate) index: u32,
    pub(crate) metrics: Metrics,
}

/// The fonts an app registered, in registration order.
#[derive(Default)]
pub struct FontLibrary {
    pub(crate) fonts: Vec<FontEntry>,
}

impl FontLibrary {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the first face of a TrueType or OpenType file, or the face `index` of a collection.
    /// Returns a resource error when the data is not a font.
    pub fn register(
        &mut self,
        data: impl Into<Arc<[u8]>>,
        index: u32,
        description: FontDescription,
    ) -> Result<FontId, Error> {
        let data: Arc<[u8]> = data.into();
        let face = ttf_parser::Face::parse(&data, index).map_err(|e| {
            Error::resource(format!(
                "the font data for \"{}\" cannot be read: {e}",
                description.family
            ))
        })?;
        let units = f32::from(face.units_per_em()).max(1.0);
        let metrics = Metrics {
            ascent: f32::from(face.ascender()) / units,
            descent: -f32::from(face.descender()) / units,
            line_gap: f32::from(face.line_gap()) / units,
            units_per_em: units,
        };
        let id = FontId(self.fonts.len() as u64);
        self.fonts.push(FontEntry {
            description,
            data,
            index,
            metrics,
        });
        Ok(id)
    }

    /// The face registered as `id`.
    pub fn description(&self, id: FontId) -> Option<&FontDescription> {
        self.fonts.get(id.0 as usize).map(|f| &f.description)
    }

    /// The vertical metrics of `id`.
    pub fn metrics(&self, id: FontId) -> Option<Metrics> {
        self.fonts.get(id.0 as usize).map(|f| f.metrics)
    }

    /// The raw font data of `id`.
    pub fn data(&self, id: FontId) -> Option<(&Arc<[u8]>, u32)> {
        self.fonts.get(id.0 as usize).map(|f| (&f.data, f.index))
    }

    /// The registered face of `family` that fits `weight` and `italic` best: the same slant when one
    /// exists, then the nearest weight, preferring the heavier on a tie. `None` when the family has
    /// no face registered.
    pub fn find(&self, family: &str, weight: Weight, italic: bool) -> Option<FontId> {
        let faces: Vec<(usize, &FontEntry)> = self
            .fonts
            .iter()
            .enumerate()
            .filter(|(_, f)| f.description.family.eq_ignore_ascii_case(family))
            .collect();
        let slant = if faces.iter().any(|(_, f)| f.description.italic == italic) {
            italic
        } else {
            !italic
        };
        faces
            .into_iter()
            .filter(|(_, f)| f.description.italic == slant)
            .min_by_key(|(_, f)| {
                let distance = i32::from(f.description.weight.0).abs_diff(i32::from(weight.0));
                (distance, std::cmp::Reverse(f.description.weight))
            })
            .map(|(i, _)| FontId(i as u64))
    }

    /// A hash of the data of `id` and its face index, the same on every machine and run. It is the
    /// identity glyph caches use for a font. Hashing reads all of the data, so call it off the UI
    /// thread.
    pub fn data_hash(&self, id: FontId) -> Option<u64> {
        let entry = self.fonts.get(id.0 as usize)?;

        Some(
            crate::stable_hash(&entry.data)
                ^ u64::from(entry.index).wrapping_mul(0x9e37_79b9_7f4a_7c15),
        )
    }

    /// How many fonts are registered.
    pub fn len(&self) -> usize {
        self.fonts.len()
    }

    /// Whether no font is registered.
    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }
}
