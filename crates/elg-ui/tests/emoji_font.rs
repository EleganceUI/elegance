//! A colour emoji font that the app brings is drawn before the system's. The registry of fonts is the
//! process's, so the tests of one file share it.

use elg_text::FontLibrary;
use elg_ui::{Font, Fonts, register_emoji_font_data};

const COLOUR: &[u8] = include_bytes!("../../elg-text/tests/data/Colour.ttf");

#[test]
fn an_emoji_is_drawn_with_the_colour_font_that_the_app_brought() {
    // Without it nothing in the program has this emoji in colour: the character has no glyph there.
    let without = Fonts::bundled(FontLibrary::new(), None);
    let inter = without.resolve(&Font::inter(15.0, 400_u16)).expect("Inter");
    let before = without
        .library()
        .shape_with_fallback(inter, "\u{1F600}", 15.0)
        .expect("a run");

    assert!(
        before.glyphs.iter().all(|glyph| without
            .library()
            .description(glyph.font)
            .is_none_or(|d| d.family != "Emoji (app)")),
        "the app has brought no emoji font yet"
    );

    register_emoji_font_data(COLOUR);

    let fonts = Fonts::bundled(FontLibrary::new(), None);
    let inter = fonts.resolve(&Font::inter(15.0, 400_u16)).expect("Inter");
    let run = fonts
        .library()
        .shape_with_fallback(inter, "\u{1F600}", 15.0)
        .expect("a run");
    let families: Vec<String> = run
        .glyphs
        .iter()
        .filter_map(|glyph| fonts.library().description(glyph.font))
        .map(|description| description.family.clone())
        .collect();

    assert_eq!(families, ["Emoji (app)"]);
    assert!(fonts.library().has_color_glyphs(run.glyphs[0].font));
}
