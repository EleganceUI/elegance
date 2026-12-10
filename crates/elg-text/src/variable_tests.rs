//! Variable fonts: a face with a weight axis is drawn at the weight it is registered for.

use crate::*;

const VARIABLE: &[u8] = include_bytes!("../tests/data/Variable.ttf");

/// The width of the ink of `a` in the test font, in font units, with the weight axis at `weight`.
fn ink_width(weight: f32) -> i16 {
    let mut face = ttf_parser::Face::parse(VARIABLE, 0).unwrap();

    if weight != 400.0 {
        face.set_variation(ttf_parser::Tag::from_bytes(b"wght"), weight)
            .expect("the font has a weight axis");
    }

    let bbox = face.glyph_bounding_box(ttf_parser::GlyphId(1)).unwrap();

    bbox.x_max - bbox.x_min
}

#[test]
fn the_test_font_has_a_weight_axis_that_changes_the_outline_of_a() {
    // 300 units wide at the default, 200 more at the heavy end and 100 fewer at the light one.
    assert_eq!(ink_width(400.0), 300);
    assert_eq!(ink_width(900.0), 500);
    assert_eq!(ink_width(100.0), 200);
    assert_eq!(ink_width(650.0), 400);
}

fn library_with_weights() -> (FontLibrary, FontId, FontId, FontId) {
    let mut library = FontLibrary::new();
    let mut register = |weight: u16| {
        library
            .register(
                VARIABLE,
                0,
                FontDescription {
                    family: "Variable".into(),
                    weight: Weight(weight),
                    italic: false,
                },
            )
            .unwrap()
    };
    let (light, regular, heavy) = (register(100), register(400), register(900));

    (library, light, regular, heavy)
}

#[test]
fn each_weight_of_a_variable_font_has_the_ink_and_field_of_its_own_weight() {
    let (library, light, regular, heavy) = library_with_weights();
    let glyph = |font| library.shape(font, "a", 100.0).unwrap().glyphs[0].glyph;
    let width = |font| library.ink_bounds(font, glyph(font), 100.0).unwrap().2;

    // The square is 200, 300 and 500 units wide at an em of 1000 units.
    assert!((width(light) - 20.0).abs() < 0.01, "{}", width(light));
    assert!((width(regular) - 30.0).abs() < 0.01);
    assert!((width(heavy) - 50.0).abs() < 0.01);

    // The field is made from the outline of the weight, and is as wide on the page.
    let field = |font, kind| library.glyph_field(font, glyph(font), kind).unwrap();
    let wide = field(heavy, FieldKind::Multi);
    let narrow = field(regular, FieldKind::Multi);

    assert!(wide.width > narrow.width, "{} {}", wide.width, narrow.width);
}

#[test]
fn a_weight_outside_the_axis_is_held_to_its_range_and_a_static_font_is_not_varied() {
    let mut library = FontLibrary::new();
    let register = |library: &mut FontLibrary, weight| {
        library
            .register(
                VARIABLE,
                0,
                FontDescription {
                    family: "Variable".into(),
                    weight: Weight(weight),
                    italic: false,
                },
            )
            .unwrap()
    };
    let beyond = register(&mut library, 1000);
    let top = register(&mut library, 900);

    assert_eq!(
        library.data_hash(beyond),
        library.data_hash(top),
        "a weight past the end of the axis is the end"
    );

    // The Noto Sans subset has no axis: both weights hash as the file does.
    let noto = include_bytes!("../tests/data/NotoSans-Regular-golden.ttf");
    let description = |weight| FontDescription {
        family: "Noto".into(),
        weight: Weight(weight),
        italic: false,
    };
    let (a, b) = (
        library.register(&noto[..], 0, description(400)).unwrap(),
        library.register(&noto[..], 0, description(700)).unwrap(),
    );

    assert_eq!(library.data_hash(a), library.data_hash(b));
    assert_eq!(library.data_hash(a), Some(stable_hash(noto)));
}

#[test]
fn two_weights_of_one_file_have_two_hashes_for_the_glyph_cache_and_one_weight_has_one() {
    let (library, light, regular, heavy) = library_with_weights();
    let hashes = [light, regular, heavy].map(|font| library.data_hash(font).unwrap());

    assert_ne!(hashes[0], hashes[1]);
    assert_ne!(hashes[1], hashes[2]);
    assert_ne!(hashes[0], hashes[2]);

    let (again, _, again_regular, _) = library_with_weights();

    assert_eq!(again.data_hash(again_regular), Some(hashes[1]));
}

#[test]
fn text_shaped_at_a_heavier_weight_is_as_wide_as_the_heavier_advances() {
    let (library, _, regular, heavy) = library_with_weights();

    // The test font has no advance variation, so the advances do not change: shaping must at least
    // succeed on a face that has the axis applied.
    let light = library.shape(regular, "ab", 10.0).unwrap();
    let bold = library.shape(heavy, "ab", 10.0).unwrap();

    assert_eq!(light.glyphs.len(), 2);
    assert_eq!(light.width(), bold.width());
}
