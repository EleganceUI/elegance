use crate::*;

pub(crate) const REGULAR: &[u8] = include_bytes!("../tests/data/NotoSans-Regular-golden.ttf");
pub(crate) const BOLD: &[u8] = include_bytes!("../tests/data/NotoSans-Bold-golden.ttf");

pub(crate) fn library() -> (FontLibrary, FontId, FontId) {
    let mut library = FontLibrary::new();
    let describe = |weight| FontDescription {
        family: "Noto Sans".into(),
        weight,
        italic: false,
    };
    let regular = library
        .register(REGULAR, 0, describe(Weight::REGULAR))
        .unwrap();
    let bold = library.register(BOLD, 0, describe(Weight::BOLD)).unwrap();
    (library, regular, bold)
}

#[test]
fn a_font_registers_with_its_metrics() {
    let (library, regular, _) = library();
    let m = library.metrics(regular).unwrap();
    assert!(m.ascent > 0.8 && m.ascent < 1.3, "{m:?}");
    assert!(m.descent > 0.1 && m.descent < 0.5, "{m:?}");
    assert!(m.units_per_em >= 1000.0);
    let size = 20.0;
    assert!((m.line_height(size) - (m.ascent + m.descent + m.line_gap) * size).abs() < 1e-4);
}

#[test]
fn data_that_is_not_a_font_is_a_resource_error() {
    let mut library = FontLibrary::new();
    let error = library
        .register(
            vec![1, 2, 3],
            0,
            FontDescription {
                family: "x".into(),
                weight: Weight::REGULAR,
                italic: false,
            },
        )
        .unwrap_err();
    assert_eq!(error.kind(), elg_core::ErrorKind::Resource);
    assert!(library.is_empty());
}

#[test]
fn the_nearest_weight_of_a_family_is_found() {
    let (library, regular, bold) = library();
    assert_eq!(
        library.find("noto sans", Weight::REGULAR, false),
        Some(regular)
    );
    assert_eq!(library.find("Noto Sans", Weight::BOLD, false), Some(bold));
    assert_eq!(
        library.find("Noto Sans", Weight(500), false),
        Some(regular),
        "500 is nearer 400 than 700"
    );
    assert_eq!(
        library.find("Noto Sans", Weight(550), false),
        Some(bold),
        "a tie goes to the heavier"
    );
    assert_eq!(
        library.find("Noto Sans", Weight::LIGHT, true),
        Some(regular),
        "no italic exists, so the slant is ignored"
    );
    assert_eq!(library.find("Missing", Weight::REGULAR, false), None);
}

#[test]
fn shaping_gives_one_glyph_per_letter_with_advances_that_scale_with_size() {
    let (library, regular, _) = library();
    let small = library.shape(regular, "Hello", 10.0).unwrap();
    let large = library.shape(regular, "Hello", 20.0).unwrap();
    assert_eq!(small.glyphs.len(), 5);
    assert_eq!(
        small.glyphs.iter().map(|g| g.cluster).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );
    assert!(small.glyphs.iter().all(|g| g.advance > 0.0 && g.glyph != 0));
    assert!((large.width() - 2.0 * small.width()).abs() < 1e-3);
}

#[test]
fn bold_is_wider_than_regular_and_unknown_characters_shape_to_the_missing_glyph() {
    let (library, regular, bold) = library();
    let (r, b) = (
        library.shape(regular, "Hello world", 16.0).unwrap(),
        library.shape(bold, "Hello world", 16.0).unwrap(),
    );
    assert!(b.width() > r.width());
    let missing = library.shape(regular, "\u{4E2D}", 16.0).unwrap();
    assert_eq!(missing.glyphs.len(), 1);
    assert_eq!(missing.glyphs[0].glyph, 0);
}

#[test]
fn bad_sizes_and_unknown_fonts_do_not_panic() {
    let (library, regular, _) = library();
    for size in [0.0, -4.0, f32::NAN, f32::INFINITY] {
        let run = library.shape(regular, "ab", size).unwrap();
        assert_eq!(run.width(), 0.0, "size {size}");
    }
    assert!(library.shape(FontId(99), "ab", 12.0).is_none());
    assert_eq!(library.shape(regular, "", 12.0).unwrap().glyphs.len(), 0);
}
