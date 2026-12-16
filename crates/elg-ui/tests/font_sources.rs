//! Fonts an app brings in its program: they say what they are, and text asks for them by family.
//! The registry of fonts is the process's, so the tests of one file share it.

use elg_text::FontLibrary;
use elg_ui::{Font, Fonts, register_font_data};

const NOTO: &[u8] = include_bytes!("../../elg-text/tests/data/NotoSans-Regular-golden.ttf");
const SLANTED: &[u8] = include_bytes!("../../elg-text/tests/data/Slanted.ttf");

#[test]
fn a_font_in_the_program_is_found_by_the_family_it_says_it_is() {
    register_font_data(NOTO);
    register_font_data(SLANTED);

    let fonts = Fonts::bundled(FontLibrary::new(), None);
    let family_of = |font: Font| {
        let id = fonts.resolve(&font).expect("a face");

        fonts
            .library()
            .description(id)
            .expect("a description")
            .clone()
    };

    let noto = family_of(Font::custom("Noto Sans", 15.0, 400_u16));

    assert_eq!(noto.family, "Noto Sans");

    let slanted = family_of(Font::custom("Test Slanted", 15.0, 300_u16).italic(true));

    assert_eq!(
        (slanted.family.as_str(), slanted.italic),
        ("Test Slanted", true)
    );

    // A family that nobody brought is the platform font, which is Inter here.
    assert_eq!(
        family_of(Font::custom("Nobody", 15.0, 400_u16)).family,
        "Inter"
    );
    assert_eq!(family_of(Font::body()).family, "Inter");
}
