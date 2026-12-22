//! The fonts an app brings: a font file at an address, in a file, or in the program. A font says by
//! itself what it is (its family, whether it is slanted, its weight, the weights of its axis), so an
//! app says no more than where it is and then asks for it by its family: `Font::custom("Family",
//! size, weight)`.
//!
//! A font at an address is fetched when the app starts, and text uses the platform font until it
//! has come; the windows are laid out again then. Register fonts before the app runs.

use elg_text::{FontDescription, FontId, FontLibrary, MOST_WEIGHTS, Weight};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

enum Source {
    Url(String),
    File(PathBuf),
    Data(Arc<[u8]>),
    /// A colour emoji font, in a file or in the program.
    EmojiFile(PathBuf),
    EmojiData(Arc<[u8]>),
}

fn sources() -> &'static Mutex<Vec<Source>> {
    static SOURCES: OnceLock<Mutex<Vec<Source>>> = OnceLock::new();

    SOURCES.get_or_init(|| Mutex::new(Vec::new()))
}

fn add(source: Source) {
    sources().lock().expect("the fonts of the app").push(source);
}

/// Has the app use the font at `url`: it is fetched (on the web by the browser, so the address is
/// subject to its rules of origin), and what the file says it is names its family. TrueType and
/// OpenType files (`.ttf`, `.otf`) are read; WOFF and WOFF2, which most hosts of web fonts serve, are
/// not, and a file that is one is refused with a message that says so.
pub fn register_font_url(url: impl Into<String>) {
    add(Source::Url(url.into()));
}

/// Has the app use the font in `path`. Not on the web, which has no files.
pub fn register_font_file(path: impl Into<PathBuf>) {
    add(Source::File(path.into()));
}

/// Has the app use the font in `data`, such as one that the program includes.
pub fn register_font_data(data: impl Into<Arc<[u8]>>) {
    add(Source::Data(data.into()));
}

/// Has the app draw emoji with the colour font in `path` before it uses the system's: a COLR, `CBDT` or `sbix`
/// font. Several are tried in the order they were registered. The file is read when an emoji first needs it.
/// Not on the web, which has no files.
pub fn register_emoji_font_file(path: impl Into<PathBuf>) {
    add(Source::EmojiFile(path.into()));
}

/// The same for a colour emoji font in `data`, such as one that the program includes.
pub fn register_emoji_font_data(data: impl Into<Arc<[u8]>>) {
    add(Source::EmojiData(data.into()));
}

/// The fonts that are to be fetched, and the entries of the library that wait for them.
pub struct FontDownloads {
    waiting: Vec<(Vec<FontId>, String)>,
}

/// Registers the fonts of the app in `library`: those in the program and in files now, and room for
/// those at an address, which [`attach`](FontDownloads::attach) fetches.
pub(crate) fn register_sources(library: &mut FontLibrary) -> FontDownloads {
    let sources = sources().lock().expect("the fonts of the app");
    let mut waiting = Vec::new();

    for source in sources.iter() {
        match source {
            Source::Data(data) => add_font(library, data.clone(), "the font data"),
            Source::File(path) => match std::fs::read(path) {
                Ok(bytes) => add_font(library, Arc::from(bytes), &path.display().to_string()),
                Err(error) => elg_core::log_warning(&format!(
                    "the font {} cannot be read: {error}",
                    path.display()
                )),
            },
            Source::Url(url) => {
                waiting.push((library.register_pending_slots(MOST_WEIGHTS), url.clone()));
            }
            Source::EmojiFile(path) => {
                let font = library.register_file(path.clone(), 0, emoji_description());

                library.prefer_emoji_font(font);
            }
            Source::EmojiData(data) => {
                match library.register(data.clone(), 0, emoji_description()) {
                    Ok(font) => library.prefer_emoji_font(font),
                    Err(error) => elg_core::log_warning(&format!("the emoji font data: {error}")),
                }
            }
        }
    }

    FontDownloads { waiting }
}

/// What an emoji font of the app is called: it is found for emoji, and by no family.
fn emoji_description() -> FontDescription {
    FontDescription {
        family: "Emoji (app)".to_owned(),
        weight: Weight::REGULAR,
        italic: false,
    }
}

fn add_font(library: &mut FontLibrary, data: Arc<[u8]>, what: &str) {
    if let Err(error) = library.register_described(data, 0) {
        elg_core::log_warning(&format!("{what}: {error}"));
    }
}

impl FontDownloads {
    /// Starts to fetch the fonts, now that the library is shared. Each is given to its entries from
    /// a UI task when it has come, which also wakes the loop to show it.
    pub(crate) fn attach(self, library: &Arc<FontLibrary>) {
        for (slots, url) in self.waiting {
            let library = Arc::downgrade(library);
            let address = url.clone();

            let _ = elg_net::fetch(&url, elg_net::FetchOptions::default(), move |result| {
                elg_core::ui_tasks::post_to_ui_thread(move || {
                    let Some(library) = library.upgrade() else {
                        return;
                    };
                    let given = result
                        .and_then(|response| library.provide_described(&slots, response.body));

                    if let Err(error) = given {
                        elg_core::log_warning(&format!("the font {address}: {error}"));
                    }
                });
            });
        }
    }
}
