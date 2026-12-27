//! Shared fixtures for `elg-app` integration tests, re-exporting the public [`elg_test`] helpers
//! alongside the checked-in Noto Sans golden test fonts.
#![allow(dead_code, unused_imports)]

pub use elg_test::{
    AppHarness as Harness, Control, Counting, FakePlatform, FakeWindow, OnBuild, OnInput,
    PopupFrame, Seen, SeenFrame, WindowLog, have_gpu, held_in, images_in, one_at_a_time,
};

/// The fonts the checked-in test files make, as the system font.
pub fn test_fonts() -> elg_ui::Fonts {
    use elg_text::{FontDescription, FontLibrary, Weight};

    let mut library = FontLibrary::new();

    for (data, weight) in [
        (
            &include_bytes!("../../../elg-text/tests/data/NotoSans-Regular-golden.ttf")[..],
            400,
        ),
        (
            &include_bytes!("../../../elg-text/tests/data/NotoSans-Bold-golden.ttf")[..],
            700,
        ),
    ] {
        let description = FontDescription {
            family: "Noto Sans".to_owned(),
            weight: Weight(weight),
            italic: false,
        };

        library.register(data, 0, description).expect("a font");
    }

    elg_ui::Fonts::new(std::sync::Arc::new(library), "Noto Sans")
}
