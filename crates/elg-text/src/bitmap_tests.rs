//! Glyphs that are pictures, on small fonts of `sbix` made by make_test_fonts.py.

use crate::*;

const BITMAP: &[u8] = include_bytes!("../tests/data/Bitmap.ttf");
const BITMAPS: &[u8] = include_bytes!("../tests/data/Bitmaps.ttf");
const PRIMARY: &[u8] = include_bytes!("../tests/data/Primary.ttf");

fn description(family: &str) -> FontDescription {
    FontDescription {
        family: family.into(),
        weight: Weight::REGULAR,
        italic: false,
    }
}

#[test]
fn the_picture_of_a_glyph_has_its_pixels_and_where_it_goes_in_ems() {
    let mut library = FontLibrary::new();
    let font = library.register(BITMAP, 0, description("Bitmap")).unwrap();
    let glyph = library.shape(font, "\u{1F600}", 16.0).unwrap().glyphs[0].glyph;
    let picture = library.bitmap_glyph(font, glyph).expect("it has a picture");

    // 16 by 8 pixels at 16 to the em, with its corner 2 across and 1 up from the pen.
    assert_eq!((picture.width, picture.height), (16, 8));
    assert_eq!((picture.em_width, picture.em_height), (1.0, 0.5));
    assert_eq!((picture.left, picture.bottom), (2.0 / 16.0, 1.0 / 16.0));

    // Red on the left, blue on the right, in straight alpha, from the top row down.
    assert_eq!(&picture.rgba[..4], &[255, 0, 0, 255]);
    assert_eq!(&picture.rgba[15 * 4..16 * 4], &[0, 0, 255, 255]);
    assert_eq!(picture.rgba.len(), 16 * 8 * 4);
}

#[test]
fn a_font_of_pictures_is_a_colour_font_that_draws_what_it_has_a_picture_for() {
    let mut library = FontLibrary::new();
    let font = library.register(BITMAP, 0, description("Bitmap")).unwrap();

    assert!(library.has_color_glyphs(font));
    assert!(library.draws(font, '\u{1F600}'));
    assert!(!library.draws(font, 'a'));
    assert!(library.colour_glyph(font, 1).is_none(), "it has no layers");
}

#[test]
fn an_emoji_is_taken_from_a_font_of_pictures_that_has_it() {
    let mut library = FontLibrary::new();
    let primary = library
        .register(PRIMARY, 0, description("Primary"))
        .unwrap();
    let pictures = library.register(BITMAP, 0, description("Bitmap")).unwrap();

    library.add_emoji_font(pictures);

    let run = library
        .shape_with_fallback(primary, "a\u{1F600}", 20.0)
        .unwrap();

    assert_eq!(run.glyphs[0].font, primary);
    assert_eq!(run.glyphs[1].font, pictures);
}

/// The bytes of pixels of the pictures of Bitmaps.ttf: 4 by 4 pixels of 4 bytes.
const PICTURE_BYTES: usize = 64;

#[test]
fn only_as_many_pictures_are_kept_as_the_budget_has_bytes_for_and_the_ones_let_go_come_back() {
    let mut library = FontLibrary::new();
    let font = library
        .register(BITMAPS, 0, description("Bitmaps"))
        .unwrap();

    library.set_picture_budget(100 * PICTURE_BYTES);

    // Glyphs 1 to 300 each have a picture of a red that is their number.
    for glyph in 1..=300_u32 {
        let picture = library.bitmap_glyph(font, glyph).expect("a picture");

        assert_eq!(picture.rgba[0], (glyph - 1) as u8);
    }

    assert_eq!(library.bitmaps.len(), 100);

    // The first was the first to go, and is made again as it was.
    let again = library.bitmap_glyph(font, 1).unwrap();

    assert_eq!(again.rgba[0], 0);
    assert_eq!(library.bitmaps.len(), 100);
}

#[test]
fn a_screenful_of_more_than_256_pictures_is_kept_with_the_default_budget() {
    let mut library = FontLibrary::new();
    let font = library
        .register(BITMAPS, 0, description("Bitmaps"))
        .unwrap();
    let first: Vec<_> = (1..=300)
        .map(|glyph| library.bitmap_glyph(font, glyph).unwrap())
        .collect();
    let second: Vec<_> = (1..=300)
        .map(|glyph| library.bitmap_glyph(font, glyph).unwrap())
        .collect();

    assert!(
        first
            .iter()
            .zip(&second)
            .all(|(a, b)| std::sync::Arc::ptr_eq(a, b))
    );
}

#[test]
fn a_picture_that_was_used_again_is_kept_before_one_that_was_not() {
    let mut library = FontLibrary::new();
    let font = library
        .register(BITMAPS, 0, description("Bitmaps"))
        .unwrap();

    library.set_picture_budget(10 * PICTURE_BYTES);

    let first = library.bitmap_glyph(font, 1).unwrap();
    let second = library.bitmap_glyph(font, 2).unwrap();

    for glyph in 3..=10 {
        library.bitmap_glyph(font, glyph);
    }

    // The first is used again, so the second is the one that goes when one more is made.
    library.bitmap_glyph(font, 1);
    library.bitmap_glyph(font, 11);

    let kept = library.bitmap_glyph(font, 1).unwrap();
    let made_again = library.bitmap_glyph(font, 2).unwrap();

    assert!(std::sync::Arc::ptr_eq(&first, &kept));
    assert!(!std::sync::Arc::ptr_eq(&second, &made_again));
}

#[test]
fn a_picture_larger_than_the_budget_is_still_kept_until_another_is_used() {
    let mut library = FontLibrary::new();
    let font = library
        .register(BITMAPS, 0, description("Bitmaps"))
        .unwrap();

    library.set_picture_budget(1);

    let only = library.bitmap_glyph(font, 1).unwrap();

    assert!(std::sync::Arc::ptr_eq(
        &only,
        &library.bitmap_glyph(font, 1).unwrap()
    ));
    assert_eq!(library.bitmaps.len(), 1);
}
