//! The fonts that are in every app: Inter (upright and italic) and JetBrains Mono, the Latin part of
//! each. They are the fonts that text falls back to for a glyph its font has not, and for a font that
//! has not come yet, and on the web the platform font is Inter. All are variable fonts with a weight
//! axis, which a font file's own description turns into an entry for each hundred of the axis.
//!
//! On the web the program has the Latin fonts without their outlines (`assets/fonts/metrics/`: the
//! character map, the advances and the shaping tables, which is all that laying out text needs) and the
//! complete files are fetched beside the page, started by the page itself while the program loads: text
//! is laid out as it will be and is drawn when the outlines come. A desktop has the complete fonts in
//! the program.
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

// The same fonts without their outlines, which the program of a page has instead of the complete ones.
#[cfg(any(target_arch = "wasm32", test))]
const INTER_METRICS: &[u8] = include_bytes!("../../assets/fonts/metrics/Inter.ttf");
#[cfg(any(target_arch = "wasm32", test))]
const INTER_ITALIC_METRICS: &[u8] = include_bytes!("../../assets/fonts/metrics/InterItalic.ttf");
#[cfg(any(target_arch = "wasm32", test))]
const MONO_METRICS: &[u8] = include_bytes!("../../assets/fonts/metrics/JetBrainsMono.ttf");

/// Where the complete fonts that a page fetches are, from the page, with the hash of their content in
/// their names (`Inter.ttf=fonts/Inter.0123456789.ttf;...`): `cargo xtask web` sets it when it builds.
/// Without it the fonts are in the folder of the fonts, with the files' own names.
const OUTLINE_NAMES: Option<&str> = option_env!("ELG_FONT_OUTLINES");

/// What the Latin fonts in the program are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Latin {
    /// The complete fonts.
    Whole,
    /// The fonts without outlines, which are fetched from the address of the fonts.
    #[cfg(any(target_arch = "wasm32", test))]
    WithoutOutlines,
}

impl Latin {
    fn of_this_platform() -> Self {
        #[cfg(target_arch = "wasm32")]
        return Self::WithoutOutlines;

        #[cfg(not(target_arch = "wasm32"))]
        Self::Whole
    }

    /// The font file of `file` (`Inter.ttf`, `InterItalic.ttf`, `JetBrainsMono.ttf`) that the program has.
    fn data(self, file: &str) -> &'static [u8] {
        match (self, file) {
            #[cfg(any(target_arch = "wasm32", test))]
            (Self::WithoutOutlines, "Inter.ttf") => INTER_METRICS,
            #[cfg(any(target_arch = "wasm32", test))]
            (Self::WithoutOutlines, "InterItalic.ttf") => INTER_ITALIC_METRICS,
            #[cfg(any(target_arch = "wasm32", test))]
            (Self::WithoutOutlines, _) => MONO_METRICS,
            (Self::Whole, "Inter.ttf") => INTER_DATA,
            (Self::Whole, "InterItalic.ttf") => INTER_ITALIC_DATA,
            (Self::Whole, _) => MONO_DATA,
        }
    }
}

/// The three Latin fonts of the program, by the name of the file of the complete font.
const LATIN_FILES: [&str; 3] = ["Inter.ttf", "InterItalic.ttf", "JetBrainsMono.ttf"];

/// The address of the complete font `file`: where the build put it, or in the folder of the fonts `base`.
fn outline_url(base: &str, file: &str) -> String {
    outline_url_in(OUTLINE_NAMES, base, file)
}

fn outline_url_in(names: Option<&str>, base: &str, file: &str) -> String {
    names
        .into_iter()
        .flat_map(|names| names.split(';'))
        .find_map(|pair| pair.strip_prefix(file)?.strip_prefix('='))
        .map_or_else(|| format!("{base}{file}"), str::to_owned)
}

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

/// The fonts that come after the program starts: the extended ones, which are fetched when their
/// characters are first wanted, and the outlines of the Latin ones, fetched at once.
pub struct ExtendedFonts {
    /// The library, once it is shared: what a request fetches into.
    library: Arc<OnceLock<Weak<FontLibrary>>>,
    /// The complete Latin fonts: the entries that wait for them, and where each is.
    outlines: Vec<(Vec<FontId>, String)>,
}

/// Registers the bundled fonts in `library` and has them tried, in that order, for the glyphs that no
/// font before them has: Inter at its regular weight, then JetBrains Mono, then (with an address for
/// them) the extended fonts, which are fetched when a character of theirs is first wanted.
pub(crate) fn register_bundled(
    library: &mut FontLibrary,
    extended_base: Option<&str>,
) -> Option<ExtendedFonts> {
    register_bundled_with(library, extended_base, Latin::of_this_platform())
}

fn register_bundled_with(
    library: &mut FontLibrary,
    extended_base: Option<&str>,
    latin: Latin,
) -> Option<ExtendedFonts> {
    let mut outlines = Vec::new();

    for file in LATIN_FILES {
        let ids = register_family(library, latin.data(file), latin != Latin::Whole);

        if latin != Latin::Whole {
            match extended_base {
                Some(base) => outlines.push((ids, outline_url(base, file))),
                None => elg_core::log_warning(&format!(
                    "the font {file} has no outlines and no address to fetch them from, so text is not drawn"
                )),
            }
        }
    }

    for family in [INTER, MONO] {
        if let Some(font) = library.find(family, elg_text::Weight::REGULAR, false) {
            library.add_fallback(font);
        }
    }

    let shared: Arc<OnceLock<Weak<FontLibrary>>> = Arc::default();

    let Some(base) = extended_base else {
        return Some(ExtendedFonts {
            library: shared,
            outlines,
        });
    };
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

    Some(ExtendedFonts {
        library: shared,
        outlines,
    })
}

impl ExtendedFonts {
    /// Says which library the extended fonts are fetched into, now that it is shared.
    pub(crate) fn attach(self, library: &Arc<FontLibrary>) {
        let _ = self.library.set(Arc::downgrade(library));

        for (ids, url) in self.outlines {
            fetch_outlines(library.clone(), ids, url);
        }
    }
}

/// Registers the faces of a Latin font file, with no outlines when the data has none. The entries made.
fn register_family(
    library: &mut FontLibrary,
    data: &'static [u8],
    without_outlines: bool,
) -> Vec<FontId> {
    let data = Arc::<[u8]>::from(data);
    let registered = if without_outlines {
        library.register_described_without_outlines(data, 0)
    } else {
        library.register_described(data, 0)
    };

    registered.unwrap_or_else(|error| {
        elg_core::log_warning(&format!("a bundled font: {error}"));

        Vec::new()
    })
}

/// Fetches the complete font at `url` and gives it to `ids` from a UI task, which also wakes the loop to
/// show it. A font that does not come leaves its text undrawn, and says so.
fn fetch_outlines(library: Arc<FontLibrary>, ids: Vec<FontId>, url: String) {
    let address = url.clone();

    // The page fetched the font while the program was loading, and the program is laid out with it.
    if let Some(body) = elg_net::take_early(&url) {
        if let Err(error) = library.provide_outlines(&ids, body) {
            elg_core::log_warning(&format!(
                "the outlines of the font {address} did not fit, so its text is not drawn: {error}"
            ));
        }

        return;
    }

    let _ = elg_net::fetch(&url, elg_net::FetchOptions::default(), move |result| {
        // Not `post_ui_task`: a font that comes while the app is still starting (on the web it is made
        // before the run begins) arrives before the run, and Elegance's own tasks of an earlier run are
        // dropped when one begins.
        elg_core::ui_tasks::post_to_ui_thread(move || {
            let given = result.and_then(|response| library.provide_outlines(&ids, response.body));

            if let Err(error) = given {
                elg_core::log_warning(&format!(
                    "the outlines of the font {address} did not come, so its text is not drawn: {error}"
                ));
            }
        });
    });
}

/// Fetches `url` and gives it to `slots` from a UI task, which also wakes the loop to show it.
fn fetch_into(library: Arc<FontLibrary>, slots: Vec<FontId>, url: String) {
    let address = url.clone();
    let library = Arc::downgrade(&library);

    let _ = elg_net::fetch(&url, elg_net::FetchOptions::default(), move |result| {
        elg_core::ui_tasks::post_to_ui_thread(move || {
            let Some(library) = library.upgrade() else {
                return;
            };
            let given =
                result.and_then(|response| library.provide_described(&slots, response.body));

            if let Err(error) = given {
                elg_core::log_warning(&format!("the font {address}: {error}"));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_text::{FieldKind, Weight};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// The queue of UI tasks belongs to the process: a test that waits for a task takes this.
    static UI_TASKS: Mutex<()> = Mutex::new(());

    /// The advances and glyphs of `text` in `family` at `weight`, from the first run.
    fn run_of(library: &FontLibrary, family: &str, weight: u16, text: &str) -> Vec<(u32, f32)> {
        let id = library
            .find(family, Weight(weight), false)
            .expect("the family");
        let run = library.shape(id, text, 17.0).expect("a run");

        run.glyphs.iter().map(|g| (g.glyph, g.advance)).collect()
    }

    #[test]
    fn the_fonts_without_outlines_are_the_bundled_fonts_in_glyphs_and_advances() {
        // If a bundled font is made again and its metrics file is not, text would be laid out in one and
        // drawn in the other.
        let text = "Hamburgefonstiv 0123 AVAT fi ffl \u{e9}\u{fc}\u{2019}";
        let mut whole = FontLibrary::new();
        let mut cut = FontLibrary::new();

        register_bundled_with(&mut whole, None, Latin::Whole);
        register_bundled_with(&mut cut, None, Latin::WithoutOutlines);

        for family in [INTER, MONO] {
            for weight in [100, 400, 700, 900] {
                assert_eq!(
                    run_of(&whole, family, weight, text),
                    run_of(&cut, family, weight, text),
                    "{family} {weight}"
                );
            }
        }

        let (italic, italic_cut) = (
            whole.find(INTER, Weight(400), true).unwrap(),
            cut.find(INTER, Weight(400), true).unwrap(),
        );

        assert_eq!(
            whole.shape(italic, text, 17.0).unwrap().glyphs.len(),
            cut.shape(italic_cut, text, 17.0).unwrap().glyphs.len()
        );
        assert_eq!(whole.metrics(italic), cut.metrics(italic_cut));
    }

    #[test]
    fn a_desktop_has_complete_fonts_and_waits_for_nothing() {
        let mut library = FontLibrary::new();

        register_bundled(&mut library, None);

        assert!(!library.is_empty());
        assert!((0..library.len()).all(|i| !library.outlines_pending(FontId(i as u64))));
    }

    #[test]
    fn the_address_of_a_complete_font_is_the_one_the_build_gave_it_or_in_the_folder_of_the_fonts() {
        let names = Some(
            "Inter.ttf=fonts/Inter.0123456789.ttf;JetBrainsMono.ttf=fonts/JetBrainsMono.abcdef0123.ttf",
        );
        let base = "assets/fonts/";

        assert_eq!(
            outline_url_in(names, base, "Inter.ttf"),
            "fonts/Inter.0123456789.ttf"
        );
        assert_eq!(
            outline_url_in(names, base, "JetBrainsMono.ttf"),
            "fonts/JetBrainsMono.abcdef0123.ttf"
        );
        assert_eq!(
            outline_url_in(names, base, "InterItalic.ttf"),
            "assets/fonts/InterItalic.ttf"
        );
        assert_eq!(
            outline_url_in(None, "http://x/", "Inter.ttf"),
            "http://x/Inter.ttf"
        );
    }

    #[test]
    fn a_page_draws_text_laid_out_before_the_outlines_come_once_they_have_been_fetched() {
        let _tasks = UI_TASKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();

        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut byte = [0_u8; 1];

                    while !request.ends_with(b"\r\n\r\n") {
                        if stream.read(&mut byte).unwrap_or(0) == 0 {
                            return;
                        }

                        request.push(byte[0]);
                    }

                    let text = String::from_utf8_lossy(&request).into_owned();
                    let path = text.split_whitespace().nth(1).unwrap_or("/");
                    let body = if path.ends_with("InterItalic.ttf") {
                        INTER_ITALIC_DATA
                    } else if path.ends_with("Inter.ttf") {
                        INTER_DATA
                    } else {
                        MONO_DATA
                    };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );

                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body);
                });
            }
        });

        let base = format!("http://127.0.0.1:{port}/");
        let mut library = FontLibrary::new();
        let extended = register_bundled_with(&mut library, Some(&base), Latin::WithoutOutlines);
        let library = Arc::new(library);
        let inter = library.find(INTER, Weight(400), false).expect("Inter");
        let glyph = library.shape(inter, "a", 17.0).unwrap().glyphs[0].glyph;

        // Laid out, with nothing to draw.
        assert!(library.outlines_pending(inter));
        assert!(
            library
                .glyph_field(inter, glyph, FieldKind::Multi)
                .is_none()
        );

        extended.expect("fonts that come later").attach(&library);

        let started = Instant::now();

        while library.outlines_pending(inter) && started.elapsed() < Duration::from_secs(20) {
            elg_core::ui_tasks::run_ui_tasks();
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(
            !library.outlines_pending(inter),
            "the outlines did not come"
        );
        assert!(
            library
                .glyph_field(inter, glyph, FieldKind::Multi)
                .is_some()
        );
        assert!(library.epoch() >= 1);
    }

    #[test]
    fn outlines_that_do_not_come_leave_the_text_undrawn_and_say_so() {
        let _tasks = UI_TASKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        // A port that nothing listens on.
        let port = TcpListener::bind("127.0.0.1:0")
            .expect("a port")
            .local_addr()
            .expect("an address")
            .port();
        let base = format!("http://127.0.0.1:{port}/");
        let mut library = FontLibrary::new();
        let extended = register_bundled_with(&mut library, Some(&base), Latin::WithoutOutlines);
        let library = Arc::new(library);
        let inter = library.find(INTER, Weight(400), false).expect("Inter");

        extended.expect("fonts that come later").attach(&library);

        let started = Instant::now();
        let said = |lines: Vec<String>| {
            lines
                .iter()
                .any(|line| line.contains("did not come, so its text is not drawn"))
        };

        while !said(elg_core::recent_log_lines()) && started.elapsed() < Duration::from_secs(20) {
            elg_core::ui_tasks::run_ui_tasks();
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(said(elg_core::recent_log_lines()), "no warning was logged");
        assert!(library.outlines_pending(inter));
    }

    /// A server that takes each connection and closes it a second later without a word, so that a fetch from
    /// it fails late on every system: a port that nothing listens on is refused at once on Linux and after
    /// about two seconds of retries on Windows, and a test that waits a fixed time for the refusal is a test
    /// of the system's clock.
    fn a_port_whose_answer_comes_late() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();

        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let Ok(connection) = connection else { break };

                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(1));
                    drop(connection);
                });
            }
        });

        port
    }

    #[test]
    fn an_answer_that_comes_before_the_run_begins_is_not_lost() {
        let _tasks = UI_TASKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let port = a_port_whose_answer_comes_late();
        let base = format!("http://127.0.0.1:{port}/");
        let mut library = FontLibrary::new();
        let extended = register_bundled_with(&mut library, Some(&base), Latin::WithoutOutlines);
        let library = Arc::new(library);
        let posted = Arc::new(AtomicUsize::new(0));
        let counting = posted.clone();

        elg_core::ui_tasks::set_ui_task_waker(Some(Arc::new(move || {
            counting.fetch_add(1, Ordering::SeqCst);
        })));

        extended.expect("fonts that come later").attach(&library);

        // The answers come while nothing runs yet: the test waits until one has been posted, and not for a
        // time. Then the run begins, as on the web, where the fonts are asked for before the window is made.
        let deadline = Instant::now() + Duration::from_secs(30);

        while posted.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }

        elg_core::ui_tasks::set_ui_task_waker(None);

        assert!(posted.load(Ordering::SeqCst) > 0, "no answer was posted");

        elg_core::ui_tasks::begin_ui_tasks();
        elg_core::ui_tasks::run_ui_tasks();

        assert!(
            elg_core::recent_log_lines()
                .iter()
                .any(|line| line.contains("did not come, so its text is not drawn")),
            "the answer was dropped with the tasks of the run before"
        );
    }
}
