//! An app keeps the fields of the glyphs it draws on the disk, in the folder `ELG_GLYPH_CACHE` names or else the
//! system's cache folder, so that its next run reads them and makes none again.
//!
//! This is a program of one test: it sets the environment variable that the app reads when it starts.

mod common;

use common::*;
use elg_app::{ViewContent, WindowDesc};
use elg_ui::{IntoView, Text};
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_secs(30);

/// The files in `dir`, which does not exist until something is kept in it.
fn files_in(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| entries.count())
}

#[test]
fn an_app_keeps_the_fields_of_the_glyphs_it_draws_in_the_cache_folder_of_the_environment() {
    if !have_gpu() {
        return;
    }

    let dir = std::env::temp_dir().join(format!("elg-app-glyph-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    // SAFETY: nothing else in this program reads or writes the environment while it runs: it is its only test.
    unsafe { std::env::set_var("ELG_GLYPH_CACHE", &dir) };

    let _one = one_at_a_time();
    let mut h = Harness::new();

    h.app.set_fonts(test_fonts());
    h.app.window(
        WindowDesc::new("text").size(160, 60),
        ViewContent::new(Text::new("HELLO").into_view()),
    );

    // The run ends from another thread once the fields are kept, as they are made after the first frame.
    let quitter = h.app.handle();
    let watched = dir.clone();

    std::thread::spawn(move || {
        let deadline = Instant::now() + LONG;

        while files_in(&watched) < 4 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }

        quitter.quit();
    });

    h.run().expect("the run ends well");

    // "HELLO" has four different letters.
    assert!(files_in(&dir) >= 4, "{} fields were kept", files_in(&dir));

    let _ = std::fs::remove_dir_all(&dir);
}
