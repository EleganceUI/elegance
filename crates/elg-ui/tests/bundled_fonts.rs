//! The fonts that are in every app: Inter and JetBrains Mono, as the platform font where there is no
//! other and as the fallback for glyphs and for fonts that are not there.

use elg_geometry::{ProposedSize, Size};
use elg_text::{FontDescription, FontLibrary, Weight};
use elg_ui::{EnvironmentValues, Font, Fonts, FontsKey, IntoView, Mount, Text, TreeRef};

const NOTO: &[u8] = include_bytes!("../../elg-text/tests/data/NotoSans-Regular-golden.ttf");

fn width_of(fonts: &Fonts, font: Font, text: &str) -> f32 {
    let tree = TreeRef::new();
    let mut environment = EnvironmentValues::new();

    environment.set::<FontsKey>(Some(fonts.clone()));

    let view = Text::new(text).font(font).into_view();
    let mount = Mount::new(&tree, &view, environment);
    let Size { width, .. } = tree.size_that_fits(mount.root(), ProposedSize::default());

    width
}

fn inter_only() -> Fonts {
    Fonts::bundled(FontLibrary::new(), None)
}

#[test]
fn with_no_font_of_its_own_the_platform_font_is_inter_at_every_weight() {
    let fonts = inter_only();
    let regular = fonts.resolve(&Font::platform(15.0, 400_u16));
    let inter = fonts.resolve(&Font::inter(15.0, 400_u16));

    assert!(regular.is_some());
    assert_eq!(regular, inter);

    // Each weight is a face of its own, from the weight axis of one file: the bold is wider.
    let light = width_of(&fonts, Font::inter(15.0, 300_u16), "Elegance");
    let bold = width_of(&fonts, Font::inter(15.0, 800_u16), "Elegance");

    assert!(light > 30.0, "{light}");
    assert!(bold > light + 2.0, "{bold} is not wider than {light}");
}

#[test]
fn inter_has_an_italic_that_is_found_for_italic_text() {
    let fonts = inter_only();
    let upright = fonts.resolve(&Font::inter(15.0, 400_u16)).unwrap();
    let slanted = fonts
        .resolve(&Font::inter(15.0, 400_u16).italic(true))
        .unwrap();
    let library = fonts.library();

    assert_ne!(upright, slanted);
    assert!(library.description(slanted).unwrap().italic);
    assert!(!library.description(upright).unwrap().italic);
}

#[test]
fn the_mono_font_gives_every_character_the_same_room() {
    let fonts = inter_only();
    let narrow = width_of(&fonts, Font::mono(15.0, 400_u16), "iiiiiiii");
    let wide = width_of(&fonts, Font::mono(15.0, 400_u16), "WWWWWWWW");
    let inter = width_of(&fonts, Font::inter(15.0, 400_u16), "iiiiiiii");

    assert!((narrow - wide).abs() < 0.5, "{narrow} against {wide}");
    assert!(
        narrow > inter * 1.5,
        "mono {narrow} is not wider than Inter {inter}"
    );
}

#[test]
fn a_glyph_the_font_has_not_is_drawn_from_inter_and_a_family_that_is_not_there_is_the_platform_font()
 {
    let mut library = FontLibrary::new();
    let noto = library
        .register(
            NOTO,
            0,
            FontDescription {
                family: "Noto".to_owned(),
                weight: Weight::REGULAR,
                italic: false,
            },
        )
        .unwrap();

    let fonts = Fonts::bundled(library, Some("Noto"));
    let inter = fonts.resolve(&Font::inter(15.0, 400_u16)).unwrap();

    // The test font has no accented letters; Inter has.
    let run = fonts
        .library()
        .shape_with_fallback(noto, "\u{e9}", 15.0)
        .expect("a run");

    assert!(
        run.glyphs.iter().all(|glyph| glyph.font == inter),
        "{:?}",
        run.glyphs
    );

    // A custom font that has not come: its family is not there, so Inter draws, and what asks for
    // no family is drawn by the platform font.
    assert_eq!(
        fonts.resolve(&Font::custom("Late", 15.0, 400_u16)),
        Some(inter)
    );
    assert_eq!(fonts.resolve(&Font::body()), Some(noto));
}
