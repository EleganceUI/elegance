//! The fonts that are in every app: Inter, and JetBrains Mono for what is monospaced. They are the
//! fonts that text falls back to for a glyph its font has not, and for a font that has not come
//! yet, and on the web the platform font is Inter. Both are variable fonts with a weight axis;
//! they are registered once for each weight a view can ask for, over the same data.

use elg_text::{FontDescription, FontLibrary, Weight};
use std::sync::Arc;

/// The family of the bundled sans-serif font.
pub const INTER: &str = "Inter";

/// The family of the bundled monospaced font.
pub const MONO: &str = "JetBrains Mono";

const INTER_DATA: &[u8] = include_bytes!("../../assets/fonts/Inter.ttf");
const MONO_DATA: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono.ttf");

/// The weights that get an entry; the nearest draws the weights between, and the weight axis of the
/// font is held to the weight of the entry.
const WEIGHTS: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];

/// Registers the bundled fonts in `library` and has them tried, in that order, for the glyphs that no
/// font before them has: Inter at its regular weight, then JetBrains Mono.
pub(crate) fn register_bundled(library: &mut FontLibrary) {
    let regular = register_family(library, INTER, INTER_DATA, 900);
    let mono = register_family(library, MONO, MONO_DATA, 800);

    if let Some(font) = regular {
        library.add_fallback(font);
    }

    if let Some(font) = mono {
        library.add_fallback(font);
    }
}

/// Registers the font once for each weight up to `heaviest`; returns the regular one.
fn register_family(
    library: &mut FontLibrary,
    family: &str,
    data: &'static [u8],
    heaviest: u16,
) -> Option<elg_text::FontId> {
    let data: Arc<[u8]> = Arc::from(data);
    let mut regular = None;

    for weight in WEIGHTS.into_iter().filter(|weight| *weight <= heaviest) {
        let description = FontDescription {
            family: family.to_owned(),
            weight: Weight(weight),
            italic: false,
        };

        match library.register(data.clone(), 0, description) {
            Ok(font) if weight == 400 => regular = Some(font),
            Ok(_) => {}
            Err(error) => elg_core::log_warning(&format!("the bundled font {family}: {error}")),
        }
    }

    regular
}
