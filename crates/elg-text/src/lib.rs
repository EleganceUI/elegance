//! Fonts, shaping, layout and glyph distance fields.

mod boundaries;
mod field;
mod font;
mod layout;
mod shape;
mod wrap;

pub use boundaries::{character_boundary, paragraph_around, word_around};
pub use field::{FIELD_EM_PIXELS, FIELD_PADDING, FIELD_RANGE, GlyphField};
pub use font::{FontDescription, FontId, FontLibrary, Metrics, Weight};
pub use layout::{CaretStop, LaidGlyph, LayoutOptions, Line, TextAlignment, TextLayout};
pub use shape::{ShapedGlyph, ShapedRun};
pub use wrap::{BreakGlyph, FIT_TOLERANCE, LineRange, breaks_anywhere, trimmed_width, wrap};

#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod tests;
