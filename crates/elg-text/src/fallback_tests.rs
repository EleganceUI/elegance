//! Glyph fallback, on small fonts of squares: one with a, b, a space and a heart, one with c, d,
//! a CJK character and a face, and one that draws the face and the heart in colour layers.

use crate::*;

const PRIMARY: &[u8] = include_bytes!("../tests/data/Primary.ttf");
const FALLBACK: &[u8] = include_bytes!("../tests/data/Fallback.ttf");
const COLOUR: &[u8] = include_bytes!("../tests/data/Colour.ttf");

const SIZE: f32 = 10.0;

fn description(family: &str) -> FontDescription {
    FontDescription {
        family: family.to_owned(),
        weight: Weight::REGULAR,
        italic: false,
    }
}

struct Fonts {
    library: FontLibrary,
    primary: FontId,
    fallback: FontId,
    colour: FontId,
}

/// The three fonts, with the second tried after the first for what the text does not have, and the
/// colour font tried for emoji.
fn fonts() -> Fonts {
    let mut library = FontLibrary::new();
    let primary = library
        .register(PRIMARY, 0, description("Primary"))
        .unwrap();
    let fallback = library
        .register(FALLBACK, 0, description("Fallback"))
        .unwrap();
    let colour = library.register(COLOUR, 0, description("Colour")).unwrap();

    library.add_fallback(fallback);
    library.add_emoji_font(colour);

    Fonts {
        library,
        primary,
        fallback,
        colour,
    }
}

fn fonts_of(run: &ShapedRun) -> Vec<FontId> {
    run.glyphs.iter().map(|g| g.font).collect()
}

#[test]
fn a_character_the_font_lacks_is_drawn_from_the_first_font_of_the_chain_that_has_it() {
    let f = fonts();

    let run = f
        .library
        .shape_with_fallback(f.primary, "acb\u{4E2D}", SIZE)
        .unwrap();

    assert_eq!(
        fonts_of(&run),
        [f.primary, f.fallback, f.primary, f.fallback]
    );
    assert!(run.glyphs.iter().all(|g| g.glyph != 0));

    // Each glyph still names the text it stands for.
    let clusters: Vec<usize> = run.glyphs.iter().map(|g| g.cluster).collect();

    assert_eq!(clusters, [0, 1, 2, 3]);
}

#[test]
fn text_the_font_has_is_shaped_as_it_was_and_a_character_no_font_has_stays_the_missing_glyph() {
    let f = fonts();

    let plain = f.library.shape(f.primary, "ab", SIZE).unwrap();
    let same = f
        .library
        .shape_with_fallback(f.primary, "ab", SIZE)
        .unwrap();

    assert_eq!(plain, same);

    let run = f
        .library
        .shape_with_fallback(f.primary, "a\u{0416}b", SIZE)
        .unwrap();

    assert_eq!(fonts_of(&run), [f.primary, f.primary, f.primary]);
    assert_eq!(run.glyphs[1].glyph, 0, "drawn as the font's missing glyph");
}

#[test]
fn clusters_are_the_byte_offsets_of_the_whole_text_after_a_fallback() {
    let f = fonts();
    let text = "a\u{4E2D}\u{4E2D}b";

    let run = f
        .library
        .shape_with_fallback(f.primary, text, SIZE)
        .unwrap();
    let clusters: Vec<usize> = run.glyphs.iter().map(|g| g.cluster).collect();

    assert_eq!(clusters, [0, 1, 4, 7]);
}

#[test]
fn an_emoji_is_drawn_in_colour_from_an_emoji_font_before_the_chain_has_it_plain() {
    let f = fonts();

    // The chain's face has this character too, plain; the colour font is asked first.
    let run = f
        .library
        .shape_with_fallback(f.primary, "a\u{1F600}", SIZE)
        .unwrap();

    assert_eq!(fonts_of(&run), [f.primary, f.colour]);
}

#[test]
fn emoji_fonts_the_app_prefers_come_before_the_others_in_the_order_it_named_them() {
    let mut f = fonts();
    let first = f
        .library
        .register(COLOUR, 0, description("First of the app"))
        .unwrap();
    let second = f
        .library
        .register(COLOUR, 0, description("Second of the app"))
        .unwrap();

    // The font that the system has is tried first until the app names its own.
    let before = f
        .library
        .shape_with_fallback(f.primary, "a\u{1F600}", SIZE)
        .unwrap();

    assert_eq!(fonts_of(&before), [f.primary, f.colour]);

    f.library.prefer_emoji_font(first);
    f.library.prefer_emoji_font(second);

    let after = f
        .library
        .shape_with_fallback(f.primary, "a\u{1F600}", SIZE)
        .unwrap();

    assert_eq!(fonts_of(&after), [f.primary, first]);

    // The first one named is the first tried; the next goes behind it, and the system's font stays last.
    assert_eq!(f.library.emoji_fonts(), [first, second, f.colour]);
}

#[test]
fn a_character_that_asks_for_emoji_with_a_selector_leaves_the_font_that_has_it_plain() {
    let f = fonts();
    let heart = "\u{2764}";

    // The text font has the heart, so as text it stays there.
    let text = f
        .library
        .shape_with_fallback(f.primary, heart, SIZE)
        .unwrap();

    assert_eq!(fonts_of(&text), [f.primary]);

    // With the emoji selector it is drawn in colour, and the selector, which has no glyph of its
    // own to draw, goes with it.
    let emoji = f
        .library
        .shape_with_fallback(f.primary, "\u{2764}\u{FE0F}", SIZE)
        .unwrap();

    assert_eq!(fonts_of(&emoji), [f.colour]);

    // With the text selector it stays in the text font, which has no glyph for the selector.
    let forced = f
        .library
        .shape_with_fallback(f.primary, "\u{2764}\u{FE0E}", SIZE)
        .unwrap();

    assert_eq!(forced.glyphs[0].font, f.primary);
}

#[test]
fn a_character_with_no_glyph_in_a_font_is_not_taken_for_drawn_there() {
    let f = fonts();

    // Primary has glyph shapes for a, b, a space and a heart; the rest has no glyph in it. The
    // colour font has layers, and so counts as a colour font; the primary has none.
    assert!(f.library.draws(f.primary, 'a'));
    assert!(!f.library.draws(f.primary, 'c'));
    assert!(f.library.draws(f.primary, ' '));
    assert!(f.library.has_color_glyphs(f.colour));
    assert!(!f.library.has_color_glyphs(f.primary));
}

#[test]
fn an_icon_font_does_not_fall_back() {
    let mut f = fonts();

    f.library.mark_icon_font(f.primary);

    let run = f
        .library
        .shape_with_fallback(f.primary, "ac", SIZE)
        .unwrap();

    assert_eq!(fonts_of(&run), [f.primary, f.primary]);
    assert_eq!(run.glyphs[1].glyph, 0);
}

#[test]
fn laid_out_text_keeps_the_font_of_each_glyph_and_the_caret_stops_at_clusters() {
    let f = fonts();
    let text = "ac b";
    let layout = f
        .library
        .layout(text, &LayoutOptions::new(f.primary, SIZE))
        .unwrap();
    let line = &layout.lines()[0];
    let fonts: Vec<FontId> = line.glyphs.iter().map(|g| g.font).collect();

    assert_eq!(fonts, [f.primary, f.fallback, f.primary, f.primary]);

    let bytes: Vec<usize> = layout.caret_stops().iter().map(|s| s.byte).collect();

    assert!(bytes.windows(2).all(|pair| pair[0] <= pair[1]));
    assert_eq!(bytes.last(), Some(&text.len()));
}

#[test]
fn a_font_registered_by_its_file_is_read_when_it_is_first_needed() {
    let dir = std::env::temp_dir().join(format!("elg-text-lazy-{}", std::process::id()));

    std::fs::create_dir_all(&dir).unwrap();

    let path = dir.join("Fallback.ttf");

    std::fs::write(&path, FALLBACK).unwrap();

    let mut library = FontLibrary::new();
    let primary = library
        .register(PRIMARY, 0, description("Primary"))
        .unwrap();
    let lazy = library.register_file(&path, 0, description("Lazy"));
    let missing = library.register_file(dir.join("Missing.ttf"), 0, description("Missing"));

    library.add_fallback(missing);
    library.add_fallback(lazy);

    // Registering read nothing: removing the file before the first use makes it unreadable.
    let early = library.shape_with_fallback(primary, "ab", SIZE).unwrap();

    assert_eq!(fonts_of(&early), [primary, primary]);

    let run = library.shape_with_fallback(primary, "ac", SIZE).unwrap();

    assert_eq!(fonts_of(&run), [primary, lazy]);
    assert!(
        library.metrics(missing).is_none(),
        "a file that is not there has no font"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_colour_glyph_is_its_layers_with_their_colours_or_the_colour_of_the_text() {
    let f = fonts();
    let face = f
        .library
        .shape(f.colour, "\u{1F600}\u{2764}", SIZE)
        .unwrap();
    let layer = |fill: &ColourFill| match fill {
        ColourFill::Layer { glyph, color } => (*glyph, color.rgb, color.alpha),
        other => panic!("not a layer: {other:?}"),
    };

    let first = f
        .library
        .colour_glyph(f.colour, face.glyphs[0].glyph)
        .unwrap();
    let first: Vec<_> = first.fills.iter().map(layer).collect();

    assert_eq!(first.len(), 2);
    assert_eq!(first[0].1, Some([255, 200, 0]));
    assert_eq!(first[1].1, Some([0, 0, 0]));
    assert_ne!(first[0].0, first[1].0);
    assert!(first.iter().all(|layer| layer.2 == 1.0));

    let heart = f
        .library
        .colour_glyph(f.colour, face.glyphs[1].glyph)
        .unwrap();
    let heart: Vec<_> = heart.fills.iter().map(layer).collect();

    assert_eq!(heart[0].1, Some([255, 0, 0]));
    assert_eq!(heart[1].1, None, "the colour of the text");

    // A glyph that is not a colour glyph, and a font with no colour, have no layers.
    assert!(f.library.colour_glyph(f.colour, first[0].0).is_none());
    assert!(f.library.colour_glyph(f.primary, 1).is_none());
}

#[test]
fn a_character_asked_for_as_text_comes_from_the_chain_and_not_from_an_emoji_font() {
    let f = fonts();

    // The face is in the chain's font as a plain glyph and in the emoji font as colour.
    let text = f
        .library
        .shape_with_fallback(f.primary, "\u{1F600}\u{FE0E}", SIZE)
        .unwrap();

    assert_eq!(text.glyphs[0].font, f.fallback);

    // A character that only an emoji font has is not asked of it for text.
    let mut library = FontLibrary::new();
    let primary = library
        .register(PRIMARY, 0, description("Primary"))
        .unwrap();
    let colour = library.register(COLOUR, 0, description("Colour")).unwrap();

    library.add_emoji_font(colour);

    let heart_only = library
        .shape_with_fallback(primary, "\u{1F600}\u{FE0E}", SIZE)
        .unwrap();

    assert_eq!(heart_only.glyphs[0].font, primary);
    assert_eq!(heart_only.glyphs[0].glyph, 0);
}

#[test]
fn many_scattered_characters_from_fallbacks_are_each_drawn_from_theirs_in_a_long_text() {
    let f = fonts();
    let text: String = (0..3000)
        .map(|i| if i % 7 == 3 { 'c' } else { 'a' })
        .collect();

    let run = f
        .library
        .shape_with_fallback(f.primary, &text, SIZE)
        .unwrap();

    assert_eq!(run.glyphs.len(), 3000);

    for (i, glyph) in run.glyphs.iter().enumerate() {
        let expected = if i % 7 == 3 { f.fallback } else { f.primary };

        assert_eq!(glyph.font, expected, "glyph {i}");
        assert_eq!(glyph.cluster, i);
    }
}

#[test]
fn clusters_nothing_draws_keep_the_glyphs_the_text_font_made_for_them() {
    let f = fonts();

    // A combining mark after a character that no font has: one glyph for each, as the font made.
    let text = "a\u{0416}\u{0301}b";
    let plain = f.library.shape(f.primary, text, SIZE).unwrap();
    let run = f
        .library
        .shape_with_fallback(f.primary, text, SIZE)
        .unwrap();

    assert_eq!(run.glyphs, plain.glyphs);
}
