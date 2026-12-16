//! The fonts that are in every app: Inter (upright and italic) and JetBrains Mono, the Latin part of
//! each. They are the fonts that text falls back to for a glyph its font has not, and for a font that
//! has not come yet, and on the web the platform font is Inter. All are variable fonts with a weight
//! axis, which a font file's own description turns into an entry for each hundred of the axis.
//!
//! The rest of the characters (Latin Extended-B, Greek, Cyrillic, Vietnamese, symbols) are two
//! more files, `extended/`, that are not in the program: where there is an address for them (on the
//! web, beside the page) the first text that has a character of them fetches the file, and is laid out
//! again when it has come.

use elg_text::{FontId, FontLibrary, MOST_WEIGHTS};
use std::ops::RangeInclusive;
use std::sync::{Arc, OnceLock, Weak};

/// The family of the bundled sans-serif font.
pub const INTER: &str = "Inter";

/// The family of the bundled monospaced font.
pub const MONO: &str = "JetBrains Mono";

const INTER_DATA: &[u8] = include_bytes!("../../assets/fonts/Inter.ttf");
const INTER_ITALIC_DATA: &[u8] = include_bytes!("../../assets/fonts/InterItalic.ttf");
const MONO_DATA: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono.ttf");

/// The characters of the extended files, which the Latin ones lack.
const EXTENDED_RANGES: [RangeInclusive<u32>; 14] = [
    0x180..=0x24F,
    0x370..=0x3FF,
    0x400..=0x4FF,
    0x1E00..=0x1EFF,
    0x2000..=0x206F,
    0x20A0..=0x20CF,
    0x2100..=0x214F,
    0x2190..=0x21FF,
    0x2200..=0x22FF,
    0x2300..=0x23FF,
    0x25A0..=0x25FF,
    0x2600..=0x26FF,
    0x2713..=0x2713,
    0x2717..=0x2717,
];

/// The files of the extended characters, in the order they are tried: the name of the file.
const EXTENDED_FILES: [&str; 2] = ["Inter-Extended.ttf", "JetBrainsMono-Extended.ttf"];

/// Where the extended files are on this platform: beside the page on the web, where `cargo xtask web`
/// puts them, and nowhere on a desktop, whose system has fonts for those characters.
pub(crate) fn default_extended_base() -> Option<&'static str> {
    if cfg!(target_arch = "wasm32") {
        Some("assets/fonts/")
    } else {
        None
    }
}

/// The extended fonts that are waiting for their characters to be wanted.
pub struct ExtendedFonts {
    /// The library, once it is shared: what a request fetches into.
    library: Arc<OnceLock<Weak<FontLibrary>>>,
}

/// Registers the bundled fonts in `library` and has them tried, in that order, for the glyphs that no
/// font before them has: Inter at its regular weight, then JetBrains Mono, then (with an address for
/// them) the extended fonts, which are fetched when a character of theirs is first wanted.
pub(crate) fn register_bundled(
    library: &mut FontLibrary,
    extended_base: Option<&str>,
) -> Option<ExtendedFonts> {
    register_family(library, INTER_DATA);
    register_family(library, INTER_ITALIC_DATA);
    register_family(library, MONO_DATA);

    for family in [INTER, MONO] {
        if let Some(font) = library.find(family, elg_text::Weight::REGULAR, false) {
            library.add_fallback(font);
        }
    }

    let base = extended_base?;
    let shared: Arc<OnceLock<Weak<FontLibrary>>> = Arc::default();
    let mut files = Vec::new();

    for (tag, file) in EXTENDED_FILES.iter().enumerate() {
        let slots = library.register_pending_slots(MOST_WEIGHTS);

        // The fourth entry of a font with the weights 100 to 900 is the regular one.
        library.add_lazy_fallback(slots[3], EXTENDED_RANGES.to_vec(), tag);
        files.push((slots, format!("{base}{file}")));
    }

    let requested = files.clone();
    let cell = shared.clone();

    library.set_lazy_hook(Arc::new(move |tag| {
        let Some((slots, url)) = requested.get(tag).cloned() else {
            return;
        };
        let Some(library) = cell.get().and_then(Weak::upgrade) else {
            return;
        };

        fetch_into(library, slots, url);
    }));

    Some(ExtendedFonts { library: shared })
}

impl ExtendedFonts {
    /// Says which library the extended fonts are fetched into, now that it is shared.
    pub(crate) fn attach(self, library: &Arc<FontLibrary>) {
        let _ = self.library.set(Arc::downgrade(library));
    }
}

fn register_family(library: &mut FontLibrary, data: &'static [u8]) {
    if let Err(error) = library.register_described(Arc::<[u8]>::from(data), 0) {
        elg_core::log_warning(&format!("a bundled font: {error}"));
    }
}

/// Fetches `url` and gives it to `slots` from a UI task, which also wakes the loop to show it.
fn fetch_into(library: Arc<FontLibrary>, slots: Vec<FontId>, url: String) {
    let address = url.clone();

    let _ = elg_net::fetch(&url, elg_net::FetchOptions::default(), move |result| {
        elg_core::ui_tasks::post_ui_task(move || {
            let given =
                result.and_then(|response| library.provide_described(&slots, response.body));

            if let Err(error) = given {
                elg_core::log_warning(&format!("the font {address}: {error}"));
            }
        });
    });
}
