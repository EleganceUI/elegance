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

fn median(p: &[u8]) -> f32 {
    let (a, b, c) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
    a.min(b).max(a.max(b).min(c))
}

fn pixel(field: &GlyphField, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * field.width + x) * 4) as usize;
    [
        field.rgba[i],
        field.rgba[i + 1],
        field.rgba[i + 2],
        field.rgba[i + 3],
    ]
}

/// What a field holds at `distance` field pixels from the outline: 128 on it, more inside.
fn expected(distance_inside: f32) -> f32 {
    ((0.5 + distance_inside / FIELD_RANGE).clamp(0.0, 1.0)) * 255.0
}

#[test]
fn the_ends_of_a_bar_have_the_distances_the_range_promises() {
    let (library, regular, _) = library();
    // A hyphen is a plain rectangle: its left end is FIELD_PADDING pixels in from the image's edge
    // and its right end is as far from the left as the outline is wide.
    let glyph = library.shape(regular, "-", 48.0).unwrap().glyphs[0].glyph;
    let field = library
        .glyph_field(regular, glyph, FieldKind::Multi)
        .expect("a hyphen has an outline");
    let face = ttf_parser::Face::parse(REGULAR, 0).unwrap();
    let bbox = face
        .glyph_bounding_box(ttf_parser::GlyphId(glyph as u16))
        .unwrap();
    let left = FIELD_PADDING;
    let right = left
        + f32::from(bbox.x_max - bbox.x_min) * FIELD_EM_PIXELS / f32::from(face.units_per_em());
    let middle_row = field.height / 2;
    let mut checked = 0;
    for x in 0..field.width {
        let centre = x as f32 + 0.5;
        // Distance inside the outline of this pixel's centre, to the nearer end. Only pixels close to
        // an end are checked: elsewhere the top and bottom edges may be nearer.
        let distance = (centre - left).min(right - centre);
        let p = pixel(&field, x, middle_row);
        if distance.abs() <= 1.2 {
            checked += 1;
            assert!(
                (median(&p) - expected(distance)).abs() <= 8.0,
                "x {x}: median {} against {} at {distance}",
                median(&p),
                expected(distance)
            );
            assert!(
                (f32::from(p[3]) - expected(distance)).abs() <= 8.0,
                "x {x}: true distance {} against {}",
                p[3],
                expected(distance)
            );
        }
    }
    assert!(checked >= 4, "{checked} pixels checked");
    assert_eq!(pixel(&field, 0, 0)[3], 0);
    assert_eq!(pixel(&field, field.width - 1, field.height - 1)[3], 0);
}

#[test]
fn the_field_is_upright_and_its_geometry_places_it_on_the_baseline() {
    let (library, regular, _) = library();
    let glyph = library.shape(regular, "I", 48.0).unwrap().glyphs[0].glyph;
    let field = library
        .glyph_field(regular, glyph, FieldKind::Multi)
        .unwrap();
    // The top of a capital I is its tallest part: the first rows hold no outline beyond padding,
    // then the stem begins. Rows below the baseline are padding only.
    let row_has_ink = |y: u32| (0..field.width).any(|x| pixel(&field, x, y)[3] > 128);
    let first_ink = (0..field.height).find(|&y| row_has_ink(y)).unwrap();
    let last_ink = (0..field.height).rev().find(|&y| row_has_ink(y)).unwrap();
    assert!(
        (first_ink as f32 - FIELD_PADDING).abs() <= 2.0,
        "ink starts {first_ink} rows down"
    );
    assert!(last_ink as f32 >= field.height as f32 - FIELD_PADDING - 2.0);
    // Placed on the baseline at 48 points, the image's top is `top` ems above it and its bottom is
    // on or just below the baseline (an I has no descender).
    let (x, y, w, h) = field.quad(48.0);
    assert!(y < -20.0, "the image reaches well above the baseline: {y}");
    assert!(
        y + h >= -1.0 && y + h <= FIELD_PADDING + 1.0,
        "its bottom is at the baseline plus padding: {}",
        y + h
    );
    assert!(x <= 0.0 + 6.0 && w > 4.0);
    let (_, _, w2, h2) = field.quad(24.0);
    assert!(
        (w2 - w / 2.0).abs() < 1e-3 && (h2 - h / 2.0).abs() < 1e-3,
        "half the size is half the image"
    );
}

#[test]
fn a_letter_with_a_hole_has_it_outside() {
    let (library, regular, _) = library();
    let glyph = library.shape(regular, "O", 48.0).unwrap().glyphs[0].glyph;
    let field = library
        .glyph_field(regular, glyph, FieldKind::Multi)
        .unwrap();
    let centre = pixel(&field, field.width / 2, field.height / 2);
    assert!(
        median(&centre) < 100.0,
        "the counter of an O is outside the outline: {centre:?}"
    );
    let ring_row = field.height / 2;
    let left_stroke = pixel(&field, (FIELD_PADDING as u32) + 3, ring_row);
    assert!(
        median(&left_stroke) > 150.0,
        "the stroke itself is inside: {left_stroke:?}"
    );
}

#[test]
fn glyphs_without_an_outline_have_no_field() {
    let (library, regular, _) = library();
    let space = library.shape(regular, " ", 16.0).unwrap().glyphs[0].glyph;
    assert!(
        library
            .glyph_field(regular, space, FieldKind::Multi)
            .is_none()
    );
    assert!(
        library
            .glyph_field(FontId(9), 1, FieldKind::Multi)
            .is_none()
    );
    assert!(
        library
            .glyph_field(regular, u32::MAX, FieldKind::Multi)
            .is_none()
    );
}

#[test]
fn a_single_channel_field_repeats_the_true_distance_in_every_channel() {
    let (library, regular, _) = library();
    let glyph = library.shape(regular, "-", 48.0).unwrap().glyphs[0].glyph;

    let multi = library
        .glyph_field(regular, glyph, FieldKind::Multi)
        .unwrap();
    let single = library
        .glyph_field(regular, glyph, FieldKind::Single)
        .unwrap();

    assert_eq!((single.width, single.height), (multi.width, multi.height));
    assert_eq!((single.left, single.top), (multi.left, multi.top));

    for (single_pixel, multi_pixel) in single.rgba.chunks(4).zip(multi.rgba.chunks(4)) {
        assert!(
            single_pixel.iter().all(|&c| c == single_pixel[0]),
            "{single_pixel:?}"
        );

        // The multi-channel field's alpha is the true distance too.
        assert!(
            single_pixel[0].abs_diff(multi_pixel[3]) <= 2,
            "{single_pixel:?} against {multi_pixel:?}"
        );
    }
}

/// The first row of a field, counting from the top, whose pixels are inside the outline in the
/// column `x`.
fn first_inside_row(field: &GlyphField, x: u32) -> Option<f32> {
    (0..field.height)
        .find(|&y| median(&pixel(field, x, y)) > 127.5)
        .map(|y| y as f32)
}

#[test]
fn a_field_is_placed_against_the_baseline_to_within_a_fraction_of_a_pixel_for_every_glyph() {
    let (library, regular, _) = library();

    // Glyphs whose middle column runs through the flat top, so the first row inside the outline
    // there is the top of the outline. The
    // field's height is rounded up, and that slack must not move the glyph.
    for text in ["E", "T", "Z", "-", "F", "I"] {
        let glyph = library.shape(regular, text, 48.0).unwrap().glyphs[0].glyph;
        let field = library
            .glyph_field(regular, glyph, FieldKind::Multi)
            .unwrap();

        let (_, ink_top, _, _) = library.ink_bounds(regular, glyph, FIELD_EM_PIXELS).unwrap();

        // Where the outline's top edge is, in field pixels below the field's top, if the field is
        // placed `top` ems above the baseline.
        let predicted = field.top * FIELD_EM_PIXELS + ink_top;

        let middle = field.width / 2;

        // The edge lies between the last row outside and the first row inside.
        let first = first_inside_row(&field, middle).expect("the column crosses the outline");
        // The edge is within half a pixel of the first row whose centre is inside.
        let measured = first;

        assert!(
            (measured - predicted).abs() <= 0.75,
            "{text}: edge at {measured}, placed for {predicted}"
        );
    }
}

#[test]
fn the_line_end_of_crlf_text_is_before_the_carriage_return() {
    let (library, regular, _) = library();
    let layout = library
        .layout("abc\r\ndef", &LayoutOptions::new(regular, 16.0))
        .unwrap();

    let first_line: Vec<usize> = layout
        .caret_stops()
        .iter()
        .filter(|stop| stop.line == 0)
        .map(|stop| stop.byte)
        .collect();

    assert_eq!(
        first_line,
        [0, 1, 2, 3],
        "a caret can sit at the end of the line, before the CR"
    );

    let second_line: Vec<usize> = layout
        .caret_stops()
        .iter()
        .filter(|stop| stop.line == 1)
        .map(|stop| stop.byte)
        .collect();

    assert_eq!(second_line, [5, 6, 7, 8]);

    // A selection that takes in the break gets the same sliver as with a plain line feed.
    let rects = layout.selection_rects(0, 5, "abc\r\ndef", 100.0, TextAlignment::Leading, 16.0);
    let plain = layout.selection_rects(0, 3, "abc\r\ndef", 100.0, TextAlignment::Leading, 16.0);

    assert!(rects[0].width > plain[0].width);
}

#[test]
fn the_ellipsis_never_cuts_between_a_base_and_its_mark() {
    let (library, regular, _) = library();

    // The subset has no combining marks, so glyph 0 stands in; what matters is that the shaper
    // keeps one cluster for a base plus a mark, which it does when a ligature is formed.
    let text = "fi fi fi fi fi fi fi fi";
    let one = library.shape(regular, "fi", 16.0).unwrap();

    let mut options = LayoutOptions::new(regular, 16.0);
    options.line_limit = Some(1);
    options.max_width = Some(one.width() * 3.2);

    let layout = library.layout(text, &options).unwrap();
    let line = &layout.lines()[0];

    assert!(!line.ellipsis.is_empty());

    // Every cluster on the line is whole: no cluster appears both on the line and after its end.
    let end = line.end_byte;

    assert!(line.glyphs.iter().all(|glyph| glyph.cluster < end));
    assert!(text.is_char_boundary(end));
}

#[test]
fn a_pending_fallback_is_found_for_a_character_once_it_has_its_data_and_not_before() {
    const PRIMARY: &[u8] = include_bytes!("../tests/data/Primary.ttf");
    const FALLBACK: &[u8] = include_bytes!("../tests/data/Fallback.ttf");

    let description = |family: &str| FontDescription {
        family: family.to_owned(),
        weight: Weight::REGULAR,
        italic: false,
    };
    let mut library = FontLibrary::new();

    library
        .register(PRIMARY, 0, description("Primary"))
        .unwrap();

    let late = library.register_pending(description("Late"));

    library.add_fallback(late);

    // The fallback has the "c" that the primary font has not, but has no data yet: no font draws it,
    // and that answer is kept for the character.
    assert_eq!(library.font_for('c', false), None);

    library.provide(late, FALLBACK).unwrap();

    assert_eq!(library.font_for('c', false), Some(late));
}

#[test]
fn the_box_around_a_glyph_is_the_same_when_asked_again_and_scales_with_the_size() {
    let (library, regular, _) = library();
    let glyph = library.shape(regular, "a", 16.0).unwrap().glyphs[0].glyph;
    let first = library.ink_bounds(regular, glyph, 16.0).expect("a box");

    // Again, from what was kept: the same box, and at another size the box scales with it.
    assert_eq!(library.ink_bounds(regular, glyph, 16.0), Some(first));

    let double = library.ink_bounds(regular, glyph, 32.0).unwrap();

    assert!((double.2 - first.2 * 2.0).abs() < 0.01 && (double.3 - first.3 * 2.0).abs() < 0.01);

    // A space has no outline, which is kept too.
    let space = library.shape(regular, " ", 16.0).unwrap().glyphs[0].glyph;

    assert_eq!(library.ink_bounds(regular, space, 16.0), None);
    assert_eq!(library.ink_bounds(regular, space, 16.0), None);
}

#[test]
fn a_pending_font_has_no_glyphs_until_its_data_is_given_and_takes_it_once() {
    const PRIMARY: &[u8] = include_bytes!("../tests/data/Primary.ttf");

    let mut library = FontLibrary::new();
    let font = library.register_pending(FontDescription {
        family: "Late".to_owned(),
        weight: Weight::REGULAR,
        italic: false,
    });

    // Not there yet: nothing is drawn.
    assert!(!library.draws(font, 'a'));
    assert_eq!(library.data_hash(font), None);
    assert_eq!(library.epoch(), 0);

    // Data that is not a font is refused, and the face stays as it was.
    assert!(library.provide(font, &b"not a font"[..]).is_err());
    assert!(!library.draws(font, 'a'));
    assert_eq!(library.epoch(), 0);

    library.provide(font, PRIMARY).unwrap();

    assert!(library.draws(font, 'a'));
    assert!(library.data_hash(font).is_some());
    assert_eq!(library.epoch(), 1);

    // Once: a second give, or a give to a font that was not pending, is an error.
    assert!(library.provide(font, PRIMARY).is_err());

    let plain = {
        let mut other = FontLibrary::new();
        let id = other
            .register(
                PRIMARY,
                0,
                FontDescription {
                    family: "Plain".to_owned(),
                    weight: Weight::REGULAR,
                    italic: false,
                },
            )
            .unwrap();

        (other, id)
    };

    assert!(plain.0.provide(plain.1, PRIMARY).is_err());
    assert_eq!(library.epoch(), 1);
}

#[test]
fn a_font_says_what_it_is_and_the_library_registers_it_by_that() {
    const NOTO: &[u8] = include_bytes!("../tests/data/NotoSans-Regular-golden.ttf");
    const BOLD: &[u8] = include_bytes!("../tests/data/NotoSans-Bold-golden.ttf");
    const SLANTED: &[u8] = include_bytes!("../tests/data/Slanted.ttf");

    let regular = describe_font(NOTO, 0).unwrap();
    let bold = describe_font(BOLD, 0).unwrap();
    let slanted = describe_font(SLANTED, 0).unwrap();

    assert_eq!(
        (
            regular.family.as_str(),
            regular.italic,
            regular.weights.as_slice()
        ),
        ("Noto Sans", false, &[400][..])
    );
    assert_eq!(bold.weights, [700]);
    assert_eq!(
        (
            slanted.family.as_str(),
            slanted.italic,
            slanted.weights.as_slice()
        ),
        ("Test Slanted", true, &[300][..])
    );
    assert!(describe_font(b"not a font", 0).is_err());

    // The files of web fonts are refused, and the error says why.
    let woff2 = describe_font(b"wOF2\0\0\0\0", 0).unwrap_err();

    assert!(woff2.message().contains("WOFF"), "{}", woff2.message());

    // Registered with no description of the caller's, the faces are found by what they say.
    let mut library = FontLibrary::new();

    library.register_described(NOTO, 0).unwrap();
    library.register_described(BOLD, 0).unwrap();
    library.register_described(SLANTED, 0).unwrap();

    let found = |family, weight, italic| library.find(family, Weight(weight), italic);

    assert_ne!(
        found("Noto Sans", 400, false),
        found("Noto Sans", 700, false)
    );
    assert_eq!(
        found("Noto Sans", 650, false),
        found("Noto Sans", 700, false)
    );
    assert!(found("Test Slanted", 300, true).is_some());
    assert!(
        found("noto sans", 400, false).is_some(),
        "families are matched without case"
    );
}

#[test]
fn slots_for_a_font_that_is_not_here_yet_are_found_once_it_says_what_it_is() {
    const NOTO: &[u8] = include_bytes!("../tests/data/NotoSans-Regular-golden.ttf");

    let mut library = FontLibrary::new();
    let slots = library.register_pending_slots(MOST_WEIGHTS);

    assert_eq!(slots.len(), MOST_WEIGHTS);
    assert_eq!(library.find("Noto Sans", Weight::REGULAR, false), None);
    assert_eq!(library.description(slots[0]), None);

    // Data that is not a font leaves the slots as they were.
    assert!(
        library
            .provide_described(&slots, &b"not a font"[..])
            .is_err()
    );
    assert_eq!(library.epoch(), 0);

    library.provide_described(&slots, NOTO).unwrap();

    assert_eq!(
        library.find("Noto Sans", Weight(700), false),
        Some(slots[0])
    );
    assert!(library.draws(slots[0], 'a'));
    assert_eq!(
        library.description(slots[1]),
        None,
        "a font of one weight takes one slot"
    );
    assert_eq!(library.epoch(), 1);

    // Once: the slots have their font.
    assert!(library.provide_described(&slots, NOTO).is_err());
}

#[test]
fn a_lazy_fallback_is_asked_for_once_by_the_first_character_it_has_and_found_when_it_comes() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PRIMARY: &[u8] = include_bytes!("../tests/data/Primary.ttf");
    const NOTO: &[u8] = include_bytes!("../tests/data/NotoSans-Regular-golden.ttf");

    let description = FontDescription {
        family: "Primary".to_owned(),
        weight: Weight::REGULAR,
        italic: false,
    };
    let mut library = FontLibrary::new();

    library.register(PRIMARY, 0, description).unwrap();

    let slots = library.register_pending_slots(MOST_WEIGHTS);
    let asked = Arc::new(AtomicUsize::new(0));
    let tags = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (counter, seen) = (asked.clone(), tags.clone());

    // Capital letters are in the font that is to come; the primary font has only "a" and "b".
    library.add_lazy_fallback(slots[0], vec![0x41..=0x5A], 7);
    library.set_lazy_hook(Arc::new(move |tag| {
        counter.fetch_add(1, Ordering::SeqCst);
        seen.lock().unwrap().push(tag);
    }));

    // A character of the range that nothing draws asks for the font, and only the first does.
    assert_eq!(library.font_for('T', false), None);
    assert_eq!(library.font_for('Q', false), None);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(*tags.lock().unwrap(), [7]);

    // One outside every range asks for nothing.
    assert_eq!(library.font_for('\u{4e2d}', false), None);
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    library.provide_described(&slots, NOTO).unwrap();

    assert_eq!(library.font_for('T', false), Some(slots[0]));
    assert_eq!(asked.load(Ordering::SeqCst), 1, "it was asked for once");
}

const REGULAR_WITHOUT_OUTLINES: &[u8] =
    include_bytes!("../tests/data/NotoSans-Regular-metrics.ttf");

/// A library with Noto Sans registered without its outlines, and the same font as it is in
/// `library()`, for comparing.
fn library_without_outlines() -> (FontLibrary, Vec<FontId>) {
    let mut library = FontLibrary::new();
    let ids = library
        .register_described_without_outlines(REGULAR_WITHOUT_OUTLINES, 0)
        .unwrap();

    (library, ids)
}

#[test]
fn a_font_without_outlines_lays_text_out_as_the_complete_one_and_draws_once_they_come() {
    let (whole, regular, _) = library();
    let (library, ids) = library_without_outlines();
    let font = ids[0];

    // What a layout reads is the same, glyph for glyph, so that nothing moves when the outlines come.
    let text = "Waffle AV fi";
    let (a, b) = (
        whole.shape(regular, text, 20.0).unwrap(),
        library.shape(font, text, 20.0).unwrap(),
    );

    assert_eq!(
        a.glyphs
            .iter()
            .map(|g| (g.glyph, g.advance))
            .collect::<Vec<_>>(),
        b.glyphs
            .iter()
            .map(|g| (g.glyph, g.advance))
            .collect::<Vec<_>>()
    );
    assert_eq!(whole.metrics(regular), library.metrics(font));

    // Without the outlines it has the characters and draws no shape.
    let glyph = b.glyphs[1].glyph;

    assert!(library.outlines_pending(font));
    assert!(library.draws(font, 'a'), "fallback must not pass over it");
    assert!(
        !library.draws(font, '\u{4e00}'),
        "a character it does not have"
    );
    assert!(library.glyph_field(font, glyph, FieldKind::Multi).is_none());
    assert!(library.ink_bounds(font, glyph, 20.0).is_none());
    assert_eq!(library.data_hash(font), None, "nothing is cached by it yet");
    assert_eq!(library.epoch(), 0);

    library.provide_outlines(&ids, REGULAR).unwrap();

    assert!(!library.outlines_pending(font));
    assert_eq!(library.epoch(), 1);
    assert!(library.glyph_field(font, glyph, FieldKind::Multi).is_some());
    assert_eq!(
        library.ink_bounds(font, glyph, 20.0),
        whole.ink_bounds(regular, glyph, 20.0)
    );
    assert_eq!(library.data_hash(font), whole.data_hash(regular));
}

#[test]
fn outlines_are_taken_once_and_only_from_the_font_they_were_made_from() {
    const PRIMARY: &[u8] = include_bytes!("../tests/data/Primary.ttf");

    let (library, ids) = library_without_outlines();

    // Another font has other glyphs: refused, and the font stays as it was.
    assert!(library.provide_outlines(&ids, PRIMARY).is_err());
    assert!(library.provide_outlines(&ids, &b"not a font"[..]).is_err());
    assert!(library.outlines_pending(ids[0]));
    assert_eq!(library.epoch(), 0);

    library.provide_outlines(&ids, REGULAR).unwrap();

    assert!(library.provide_outlines(&ids, REGULAR).is_err(), "once");
    assert_eq!(library.epoch(), 1);

    // A font that was registered whole is not waiting for anything.
    let (whole, regular, _) = self::library();

    assert!(!whole.outlines_pending(regular));
    assert!(whole.provide_outlines(&[regular], REGULAR).is_err());
}

#[test]
fn a_font_without_outlines_stays_in_the_chain_ahead_of_the_ones_after_it() {
    const PRIMARY: &[u8] = include_bytes!("../tests/data/Primary.ttf");

    let mut library = FontLibrary::new();
    let ids = library
        .register_described_without_outlines(REGULAR_WITHOUT_OUTLINES, 0)
        .unwrap();
    let other = library
        .register(
            PRIMARY,
            0,
            FontDescription {
                family: "Other".to_owned(),
                weight: Weight::REGULAR,
                italic: false,
            },
        )
        .unwrap();

    library.add_fallback(ids[0]);
    library.add_fallback(other);

    // Both have an "a": the first is not passed over because its outlines are not here yet, which
    // would lay the text out in the other font and move it when they come.
    assert!(library.draws(other, 'a'));
    assert_eq!(library.font_for('a', false), Some(ids[0]));

    library.provide_outlines(&ids, REGULAR).unwrap();

    assert_eq!(library.font_for('a', false), Some(ids[0]));
}
