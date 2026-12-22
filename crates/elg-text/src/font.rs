//! Fonts: registering them, finding one by family and weight, and their metrics.

use elg_core::Error;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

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

/// Upper bound on font size in points so multiplying by font metrics/advances stays finite.
const MAX_FONT_SIZE: f32 = 1.0e6;

/// A font size sanitized to a finite, non-negative, bounded number of points.
pub(crate) fn sane_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(0.0, MAX_FONT_SIZE)
    } else {
        0.0
    }
}

impl Metrics {
    /// The distance between two lines of text of `size`: ascent plus descent plus the line gap.
    pub fn line_height(&self, size: f32) -> f32 {
        (self.ascent + self.descent + self.line_gap).max(0.0) * sane_size(size)
    }
}

/// What reading a font's data gives: the data and the vertical metrics it names.
#[derive(Clone)]
pub(crate) struct Loaded {
    pub(crate) data: Arc<[u8]>,
    pub(crate) metrics: Metrics,
    /// Whether it has colour layers for some glyphs.
    pub(crate) has_colr: bool,
    /// Whether it has pictures of some glyphs (sbix, or CBDT with CBLC).
    pub(crate) has_bitmaps: bool,
}

/// A parsed `rustybuzz::Face` (which also derefs to `ttf_parser::Face`) paired with the `Arc<[u8]>`
/// backing its slice so the font's OpenType tables are parsed once per face instead of on every
/// shaping/glyph call.
///
/// Field drop order is load-bearing: `face` is declared first and dropped before `_backing`.
struct OwnedShapingFace {
    face: rustybuzz::Face<'static>,
    _backing: Arc<[u8]>,
}

impl OwnedShapingFace {
    fn new(data: Arc<[u8]>, index: u32, weight: Option<u16>) -> Option<Self> {
        // SAFETY: `data` is an `Arc<[u8]>` whose heap allocation stays at a stable address for as
        // long as `_backing` lives. `face` is declared before `_backing`, so `face` is always
        // dropped first, and `face()` ties returned references to `&self` so `'static` never escapes.
        let slice: &'static [u8] = unsafe { std::slice::from_raw_parts(data.as_ptr(), data.len()) };
        let mut face = rustybuzz::Face::from_slice(slice, index)?;

        if let Some(wanted) = weight
            && let Some(axis) = face
                .variation_axes()
                .into_iter()
                .find(|a| a.tag == WEIGHT_AXIS)
        {
            let value = f32::from(wanted).clamp(axis.min_value, axis.max_value);
            face.set_variations(&[rustybuzz::Variation {
                tag: WEIGHT_AXIS,
                value,
            }]);
        }

        Some(Self {
            face,
            _backing: data,
        })
    }

    fn face(&self) -> &rustybuzz::Face<'_> {
        &self.face
    }
}

pub(crate) struct FontEntry {
    pub(crate) description: FontDescription,
    pub(crate) index: u32,
    /// Where the data is read from, for a font that was registered by its file.
    path: Option<PathBuf>,
    /// The data, read when it is first needed; `None` after a file that cannot be read or is not
    /// a font.
    loaded: OnceLock<Option<Loaded>>,
    /// Cached parsed shaping/outline face for `loaded.data`.
    base_face: OnceLock<Option<OwnedShapingFace>>,
    /// A font whose data comes later, from [`FontLibrary::provide`], and is not read from anywhere:
    /// until it comes it has no glyphs.
    pending: bool,
    /// An entry of a group that is given a font file that says what it is (family, slant, weight):
    /// until then it has no description and is not found.
    slot: bool,
    /// What a slot was told it is, paired atomically with its loaded data so concurrent readers
    /// never observe a description without data or mix two racing `provide_described` calls.
    late: OnceLock<(FontDescription, Loaded)>,
    /// The data has the metrics, the character map and the shaping tables but no outlines (see
    /// [`FontLibrary::register_described_without_outlines`]): it draws nothing until `outlines` is set.
    needs_outlines: bool,
    /// The complete font file that a font without outlines is given later, with the same glyphs.
    outlines: OnceLock<Arc<[u8]>>,
    /// Cached parsed shaping/outline face for `outlines`.
    outline_face: OnceLock<Option<OwnedShapingFace>>,
    /// Memoized content hash once the final drawable data is available, avoiding redundant
    /// full-font hashing across worker threads.
    data_hash: OnceLock<u64>,
}

/// The tag of the weight axis of a variable font.
const WEIGHT_AXIS: ttf_parser::Tag = ttf_parser::Tag::from_bytes(b"wght");

use crate::font_file::FONT_BUDGET;

impl FontEntry {
    /// What the entry is: none for a slot that has not been told.
    pub(crate) fn description(&self) -> Option<&FontDescription> {
        if self.slot {
            self.late.get().map(|(description, _)| description)
        } else {
            Some(&self.description)
        }
    }

    /// The face, at the weight this font is registered for when it has a weight axis. Everything
    /// that reads outlines or advances goes through this, so that what is shaped, measured and
    /// drawn is the same weight.
    pub(crate) fn face(&self) -> Option<&ttf_parser::Face<'_>> {
        self.shaping_face().map(|face| face.as_ref())
    }

    /// The same for shaping, parsed once and cached on the entry.
    pub(crate) fn shaping_face(&self) -> Option<&rustybuzz::Face<'_>> {
        let weight = self.description().map(|d| d.weight.0);
        if let Some(outlines) = self.outlines.get() {
            return self
                .outline_face
                .get_or_init(|| OwnedShapingFace::new(outlines.clone(), self.index, weight))
                .as_ref()
                .map(OwnedShapingFace::face);
        }

        let loaded = self.loaded()?;
        self.base_face
            .get_or_init(|| OwnedShapingFace::new(loaded.data.clone(), self.index, weight))
            .as_ref()
            .map(OwnedShapingFace::face)
    }

    /// The font file that is read: the complete one a font without outlines was given, or what the
    /// font was registered with.
    pub(crate) fn data(&self) -> Option<&Arc<[u8]>> {
        self.outlines
            .get()
            .or_else(|| self.loaded().map(|loaded| &loaded.data))
    }

    /// Whether this font was registered without outlines and has not been given them: its glyphs
    /// have advances and a place in the character map, and no shape.
    pub(crate) fn outlines_pending(&self) -> bool {
        self.needs_outlines && self.outlines.get().is_none()
    }

    /// The value of the weight axis for this font: its weight, held to the range of the axis. `None`
    /// for a face with no weight axis, which is drawn as it is.
    pub(crate) fn weight_value(&self, face: &ttf_parser::Face<'_>) -> Option<f32> {
        let axis = face
            .variation_axes()
            .into_iter()
            .find(|a| a.tag == WEIGHT_AXIS)?;
        let wanted = f32::from(self.description()?.weight.0);

        Some(wanted.clamp(axis.min_value, axis.max_value))
    }

    /// The data and metrics, reading the file the first time. `None` when it could not be read.
    pub(crate) fn loaded(&self) -> Option<&Loaded> {
        if self.slot {
            return self.late.get().map(|(_, loaded)| loaded);
        }

        // Not read from anywhere: what has been given, if anything has.
        if self.pending {
            return self.loaded.get().and_then(Option::as_ref);
        }

        self.loaded
            .get_or_init(|| {
                let path = self.path.as_ref()?;
                let read = crate::font_file::read_font_file(path, self.index, FONT_BUDGET);
                let data: Arc<[u8]> = match read {
                    Ok(bytes) => bytes.into(),
                    Err(error) => {
                        elg_core::log_warning(&format!(
                            "font \"{}\" cannot be read: {error}",
                            path.display()
                        ));

                        return None;
                    }
                };

                load(data, self.index).ok()
            })
            .as_ref()
    }
}

/// Parses `data` as a font and reads its metrics.
fn load(data: Arc<[u8]>, index: u32) -> Result<Loaded, ttf_parser::FaceParsingError> {
    let face = ttf_parser::Face::parse(&data, index)?;
    let units = f32::from(face.units_per_em()).max(1.0);
    let metrics = Metrics {
        ascent: f32::from(face.ascender()) / units,
        descent: -f32::from(face.descender()) / units,
        line_gap: f32::from(face.line_gap()) / units,
        units_per_em: units,
    };

    let has_colr = face.tables().colr.is_some();
    let table = |tag: &[u8; 4]| {
        face.raw_face()
            .table(ttf_parser::Tag::from_bytes(tag))
            .is_some()
    };
    let has_bitmaps = table(b"sbix") || (table(b"CBDT") && table(b"CBLC"));

    Ok(Loaded {
        data,
        metrics,
        has_colr,
        has_bitmaps,
    })
}

/// The fonts an app registered, in registration order.
#[derive(Default)]
pub struct FontLibrary {
    pub(crate) fonts: Vec<FontEntry>,
    pub(crate) fallbacks: crate::fallback::Fallbacks,
    /// How colour glyphs are drawn, once read: by font and glyph.
    pub(crate) colour: crate::colour::ColourCache,
    /// The same for glyphs drawn as pictures.
    pub(crate) bitmaps: crate::bitmap::BitmapCache,
    /// Paragraphs of plain text that were shaped.
    pub(crate) shaping: crate::layout::ShapeMemo,
    /// The boxes around glyphs' outlines, which every frame that draws text asks for.
    pub(crate) ink: crate::shape::InkMemo,
    /// Counts the pending faces that got their data (see [`FontLibrary::epoch`]).
    epoch: std::sync::atomic::AtomicU64,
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
        self.register_with(data.into(), index, description, false)
    }

    fn register_with(
        &mut self,
        data: Arc<[u8]>,
        index: u32,
        description: FontDescription,
        needs_outlines: bool,
    ) -> Result<FontId, Error> {
        let loaded = load(data, index).map_err(|e| {
            Error::resource(format!(
                "the font data for \"{}\" cannot be read: {e}",
                description.family
            ))
        })?;
        let id = FontId(self.fonts.len() as u64);

        self.shaping.forget();
        self.fonts.push(FontEntry {
            description,
            index,
            path: None,
            loaded: OnceLock::from(Some(loaded)),
            base_face: OnceLock::new(),
            pending: false,
            slot: false,
            late: OnceLock::new(),
            needs_outlines,
            outlines: OnceLock::new(),
            outline_face: OnceLock::new(),
            data_hash: OnceLock::new(),
        });

        Ok(id)
    }

    /// Registers a font file that says what it is: its family, whether it is slanted and its weight
    /// are read from it, and a font with a weight axis is registered for each hundred of the axis,
    /// over the same data. Returns the entries made. A resource error when it is not a font or has
    /// no family name.
    pub fn register_described(
        &mut self,
        data: impl Into<Arc<[u8]>>,
        index: u32,
    ) -> Result<Vec<FontId>, Error> {
        self.register_described_with(data.into(), index, false)
    }

    /// Registers a font file as [`register_described`](Self::register_described) does, whose outlines
    /// are not in `data` (its `glyf` and `gvar`, or `CFF `, are left out) and come later from
    /// [`provide_outlines`](Self::provide_outlines): what has the data's tables works at once (the
    /// vertical metrics, the character map, the advances and the features of shaping, so text is laid
    /// out as it will be), and what needs a shape does not until then (no glyph is drawn, and `draws`
    /// answers from the character map so that fallback does not pick another font meanwhile).
    pub fn register_described_without_outlines(
        &mut self,
        data: impl Into<Arc<[u8]>>,
        index: u32,
    ) -> Result<Vec<FontId>, Error> {
        self.register_described_with(data.into(), index, true)
    }

    fn register_described_with(
        &mut self,
        data: Arc<[u8]>,
        index: u32,
        needs_outlines: bool,
    ) -> Result<Vec<FontId>, Error> {
        let face = crate::describe::describe_font(&data, index)?;

        face.weights
            .iter()
            .map(|weight| {
                self.register_with(
                    data.clone(),
                    index,
                    FontDescription {
                        family: face.family.clone(),
                        weight: Weight(*weight),
                        italic: face.italic,
                    },
                    needs_outlines,
                )
            })
            .collect()
    }

    /// Gives the complete font file to fonts that were registered without outlines, once: it must be
    /// the file they were made from (the same glyphs and units per em). An error, and the fonts as
    /// they were, when it is not, when one of them was not registered so or has its outlines already.
    /// [`epoch`](Self::epoch) counts it, as it does the data of a pending face.
    pub fn provide_outlines(
        &self,
        ids: &[FontId],
        data: impl Into<Arc<[u8]>>,
    ) -> Result<(), Error> {
        let data: Arc<[u8]> = data.into();
        let entries: Vec<&FontEntry> = ids
            .iter()
            .map(|id| {
                self.fonts
                    .get(id.0 as usize)
                    .filter(|entry| entry.outlines_pending())
                    .ok_or_else(|| {
                        Error::usage(
                            "provide_outlines(): not a font that is waiting for its outlines",
                        )
                    })
            })
            .collect::<Result<_, _>>()?;

        for entry in &entries {
            let wanted = entry.loaded().map(|loaded| &loaded.data);
            let wanted = wanted
                .and_then(|data| ttf_parser::Face::parse(data, entry.index).ok())
                .map(|face| (face.number_of_glyphs(), face.units_per_em()));
            let given = ttf_parser::Face::parse(&data, entry.index)
                .map_err(|e| Error::resource(format!("the outlines are not a font: {e}")))?;

            if wanted != Some((given.number_of_glyphs(), given.units_per_em())) {
                return Err(Error::resource(
                    "the outlines are not of the font that was registered (its glyphs differ)",
                ));
            }
        }

        for entry in entries {
            entry.outlines.set(data.clone()).map_err(|_| {
                Error::usage("provide_outlines(): the font already has its outlines")
            })?;
        }

        self.forget_found();
        self.epoch
            .fetch_add(1, std::sync::atomic::Ordering::Release);

        Ok(())
    }

    /// Whether `font` was registered without outlines and has not been given them yet.
    pub fn outlines_pending(&self, font: FontId) -> bool {
        self.fonts
            .get(font.0 as usize)
            .is_some_and(FontEntry::outlines_pending)
    }

    /// Makes room for a font file that is not here yet, as when it is being fetched: `slots` entries
    /// (at most [`MOST_WEIGHTS`](crate::MOST_WEIGHTS) are used) that are told what the font is by
    /// [`provide_described`](Self::provide_described). Until then they have no glyphs and are not
    /// found by `find`.
    pub fn register_pending_slots(&mut self, slots: usize) -> Vec<FontId> {
        (0..slots)
            .map(|_| {
                let id = FontId(self.fonts.len() as u64);

                self.fonts.push(FontEntry {
                    description: FontDescription {
                        family: String::new(),
                        weight: Weight::REGULAR,
                        italic: false,
                    },
                    index: 0,
                    path: None,
                    loaded: OnceLock::new(),
                    base_face: OnceLock::new(),
                    pending: true,
                    slot: true,
                    late: OnceLock::new(),
                    needs_outlines: false,
                    outlines: OnceLock::new(),
                    outline_face: OnceLock::new(),
                    data_hash: OnceLock::new(),
                });

                id
            })
            .collect()
    }

    /// Gives the font file to the slots that [`register_pending_slots`](Self::register_pending_slots)
    /// made, once: it says what it is, and takes as many of the slots as it has weights. An error,
    /// and the slots as they were, when the data is not a font, the slots were not made so or were
    /// given a font already.
    pub fn provide_described(
        &self,
        slots: &[FontId],
        data: impl Into<Arc<[u8]>>,
    ) -> Result<(), Error> {
        let data: Arc<[u8]> = data.into();
        let face = crate::describe::describe_font(&data, 0)?;
        let entries: Vec<&FontEntry> = slots
            .iter()
            .map(|id| {
                self.fonts
                    .get(id.0 as usize)
                    .filter(|entry| entry.slot && entry.late.get().is_none())
                    .ok_or_else(|| {
                        Error::usage("provide_described(): not an empty slot of this library")
                    })
            })
            .collect::<Result<_, _>>()?;

        // Parse once before publishing to any slot, so a bad font leaves all slots untouched.
        let base_loaded = load(data, 0).map_err(|e| {
            Error::resource(format!(
                "the font data for \"{}\" cannot be read: {e}",
                face.family
            ))
        })?;

        for (entry, weight) in entries.iter().zip(&face.weights) {
            let description = FontDescription {
                family: face.family.clone(),
                weight: Weight(*weight),
                italic: face.italic,
            };

            entry
                .late
                .set((description, base_loaded.clone()))
                .map_err(|_| {
                    Error::usage("provide_described(): slot was already filled concurrently")
                })?;
        }

        self.forget_found();
        self.epoch
            .fetch_add(1, std::sync::atomic::Ordering::Release);

        Ok(())
    }

    /// Registers a face whose data is not there yet, as when it is being fetched: it has no glyphs
    /// until [`provide`](Self::provide) gives it the data, and [`epoch`](Self::epoch) counts that.
    pub fn register_pending(&mut self, description: FontDescription) -> FontId {
        let id = FontId(self.fonts.len() as u64);

        self.fonts.push(FontEntry {
            description,
            index: 0,
            path: None,
            loaded: OnceLock::new(),
            base_face: OnceLock::new(),
            pending: true,
            slot: false,
            late: OnceLock::new(),
            needs_outlines: false,
            outlines: OnceLock::new(),
            outline_face: OnceLock::new(),
            data_hash: OnceLock::new(),
        });

        id
    }

    /// Gives the data of a face that was registered with [`register_pending`](Self::register_pending),
    /// once. Returns an error, and leaves the face with no glyphs, when it is not such a face, was
    /// given its data already, or the data is not a font.
    pub fn provide(&self, id: FontId, data: impl Into<Arc<[u8]>>) -> Result<(), Error> {
        let entry = self
            .fonts
            .get(id.0 as usize)
            .filter(|entry| entry.pending && !entry.slot)
            .ok_or_else(|| Error::usage("provide(): the font was not registered as pending"))?;

        let loaded = load(data.into(), 0).map_err(|e| {
            Error::resource(format!(
                "the font data for \"{}\" cannot be read: {e}",
                entry.description.family
            ))
        })?;

        entry
            .loaded
            .set(Some(loaded))
            .map_err(|_| Error::usage("provide(): the font has its data already"))?;

        // A character that no font had may have one now, if this face is a fallback.
        self.forget_found();
        self.epoch
            .fetch_add(1, std::sync::atomic::Ordering::Release);

        Ok(())
    }

    /// How many pending faces have been given their data. What is laid out or drawn with a library
    /// is out of date when this has grown since.
    pub fn epoch(&self) -> u64 {
        self.epoch.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Registers the face `index` of the font file at `path`, without reading it: it is read the
    /// first time something needs the font, which is when text has a glyph that nothing before it
    /// in the fallbacks has. A file that cannot be read then is a font that has no glyphs.
    pub fn register_file(
        &mut self,
        path: impl Into<PathBuf>,
        index: u32,
        description: FontDescription,
    ) -> FontId {
        let id = FontId(self.fonts.len() as u64);

        self.fonts.push(FontEntry {
            description,
            index,
            path: Some(path.into()),
            loaded: OnceLock::new(),
            base_face: OnceLock::new(),
            pending: false,
            slot: false,
            late: OnceLock::new(),
            needs_outlines: false,
            outlines: OnceLock::new(),
            outline_face: OnceLock::new(),
            data_hash: OnceLock::new(),
        });

        id
    }

    /// The face registered as `id`.
    pub fn description(&self, id: FontId) -> Option<&FontDescription> {
        self.fonts
            .get(id.0 as usize)
            .and_then(FontEntry::description)
    }

    /// Whether `font` has colour glyphs: layers of colours to draw some of its glyphs with.
    pub fn has_color_glyphs(&self, font: FontId) -> bool {
        self.fonts
            .get(font.0 as usize)
            .and_then(FontEntry::loaded)
            .is_some_and(|loaded| loaded.has_colr || loaded.has_bitmaps)
    }

    /// Whether `font` has something to draw for `c`: a glyph with an outline, colour layers or a
    /// picture, or one for a space that draws nothing. A glyph with none of them is not drawn there.
    pub fn draws(&self, font: FontId, c: char) -> bool {
        let pending = self.outlines_pending(font);

        self.with_face(font, |face| {
            let Some(glyph) = face.glyph_index(c) else {
                return false;
            };

            // Without its outlines a font has the glyph if the character map has it: it is the font
            // that text is laid out in, and it draws once the outlines come.
            if pending {
                return true;
            }

            c.is_whitespace()
                || face.glyph_bounding_box(glyph).is_some()
                || self.colour_glyph(font, u32::from(glyph.0)).is_some()
                || self.bitmap_glyph(font, u32::from(glyph.0)).is_some()
        })
        .unwrap_or(false)
    }

    /// What is known of the face of `font`, as text for a message about a font that does not draw: which
    /// of the tables `glyf`, `loca`, `gvar`, `CFF `, `CFF2`, `fvar`, `avar`, `HVAR`, `MVAR`, `sbix` and
    /// `COLR` it has, its glyph count, whether it is variable, its axes, how many coordinates it has at
    /// the weight of the font, and whether the box of the glyph `glyph` is found in the face as the file
    /// has it and at that weight. For diagnostics: the wording is not an interface.
    pub fn describe_face(&self, font: FontId, glyph: u32) -> String {
        let Some(entry) = self.fonts.get(font.0 as usize) else {
            return "no such font".to_owned();
        };
        let Some(loaded) = entry.loaded() else {
            return "the file cannot be read, or is not a font".to_owned();
        };
        let Ok(plain) = ttf_parser::Face::parse(&loaded.data, entry.index) else {
            return "the file is not a face that ttf-parser reads".to_owned();
        };
        let Ok(id) = u16::try_from(glyph).map(ttf_parser::GlyphId) else {
            return format!("the glyph {glyph} is out of the range of a face");
        };
        let tables: Vec<&str> = [
            "glyf", "loca", "gvar", "CFF ", "CFF2", "fvar", "avar", "HVAR", "MVAR", "sbix", "COLR",
        ]
        .into_iter()
        .filter(|name| {
            plain
                .raw_face()
                .table(ttf_parser::Tag::from_bytes(&[
                    name.as_bytes()[0],
                    name.as_bytes()[1],
                    name.as_bytes()[2],
                    name.as_bytes()[3],
                ]))
                .is_some()
        })
        .collect();
        let axes: Vec<_> = plain
            .variation_axes()
            .into_iter()
            .map(|a| (a.tag.to_string(), a.min_value, a.def_value, a.max_value))
            .collect();
        let weighted = entry.face();

        format!(
            "tables {tables:?}, {} glyphs, variable {}, axes {axes:?}, coordinates at the weight {:?}; \
             the box of glyph {glyph}: in the file {:?}, at the weight {:?}",
            plain.number_of_glyphs(),
            plain.is_variable(),
            weighted
                .as_ref()
                .map(|face| face.variation_coordinates().len()),
            plain.glyph_bounding_box(id),
            weighted
                .as_ref()
                .and_then(|face| face.glyph_bounding_box(id)),
        )
    }

    /// Runs `f` on the parsed face of `font`; `None` for an unknown font or one that cannot be read.
    fn with_face<R>(&self, font: FontId, f: impl FnOnce(&ttf_parser::Face<'_>) -> R) -> Option<R> {
        let face = self.fonts.get(font.0 as usize)?.face()?;

        Some(f(face))
    }

    /// The vertical metrics of `id`.
    pub fn metrics(&self, id: FontId) -> Option<Metrics> {
        self.fonts.get(id.0 as usize)?.loaded().map(|l| l.metrics)
    }

    /// The raw font data of `id`.
    pub fn data(&self, id: FontId) -> Option<(&Arc<[u8]>, u32)> {
        let entry = self.fonts.get(id.0 as usize)?;

        Some((entry.data()?, entry.index))
    }

    /// The registered face of `family` that fits `weight` and `italic` best: the same slant when one
    /// exists, then the nearest weight, preferring the heavier on a tie. `None` when the family has
    /// no face registered.
    pub fn find(&self, family: &str, weight: Weight, italic: bool) -> Option<FontId> {
        let faces: Vec<(usize, &FontEntry)> = self
            .fonts
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                f.description()
                    .is_some_and(|d| d.family.eq_ignore_ascii_case(family))
            })
            .collect();
        let italic_of = |f: &FontEntry| f.description().is_some_and(|d| d.italic);
        let weight_of = |f: &FontEntry| f.description().map_or(0, |d| d.weight.0);
        let slant = if faces.iter().any(|(_, f)| italic_of(f) == italic) {
            italic
        } else {
            !italic
        };
        faces
            .into_iter()
            .filter(|(_, f)| italic_of(f) == slant)
            .min_by_key(|(_, f)| {
                let distance = i32::from(weight_of(f)).abs_diff(i32::from(weight.0));
                (distance, std::cmp::Reverse(weight_of(f)))
            })
            .map(|(i, _)| FontId(i as u64))
    }

    /// A hash of the data of `id` and its face index, the same on every machine and run. It is the
    /// identity glyph caches use for a font. Hashing reads all of the data, so call it off the UI
    /// thread.
    pub fn data_hash(&self, id: FontId) -> Option<u64> {
        let entry = self.fonts.get(id.0 as usize)?;

        // What is made from the outlines is cached by this hash, so there is none before they are here.
        if entry.outlines_pending() {
            return None;
        }

        let data = entry.data()?;
        let hash = *entry.data_hash.get_or_init(|| {
            let hash = crate::stable_hash(data)
                ^ u64::from(entry.index).wrapping_mul(0x9e37_79b9_7f4a_7c15);

            // A weight of a variable font is drawn differently from another of the same file. A face
            // with no weight axis keeps the hash it always had.
            let weight = entry.face().and_then(|face| entry.weight_value(face));

            match weight {
                Some(weight) => {
                    hash ^ u64::from(weight.to_bits()).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
                }
                None => hash,
            }
        });

        Some(hash)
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
