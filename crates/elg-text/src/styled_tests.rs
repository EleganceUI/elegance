//! Tests of laying text out in runs, on the Noto Sans subsets.

use crate::tests::library;
use crate::*;
use elg_geometry::Point;

const SIZE: f32 = 16.0;

fn options(font: FontId) -> LayoutOptions {
    LayoutOptions::new(font, SIZE)
}

fn width_of(library: &FontLibrary, font: FontId, text: &str) -> f32 {
    library.shape(font, text, SIZE).unwrap().width()
}

#[test]
fn a_run_is_shaped_in_its_own_font_and_the_width_is_that_of_the_pieces() {
    let (library, regular, bold) = library();
    let runs = [StyledRun::new(6..11, bold)];

    let layout = library
        .layout_runs("Hello world", &runs, &options(regular))
        .unwrap();
    let glyphs = &layout.lines()[0].glyphs;

    assert!(glyphs[..6].iter().all(|g| g.font == regular && g.run == 0));
    assert!(glyphs[6..].iter().all(|g| g.font == bold && g.run == 1));

    let pieces = width_of(&library, regular, "Hello ") + width_of(&library, bold, "world");

    assert!((layout.width() - pieces).abs() < 1e-3);
}

#[test]
fn no_runs_is_the_layout_of_the_text() {
    let (library, regular, _) = library();
    let mut wrapping = options(regular);
    wrapping.max_width = Some(60.0);

    let text = "A text that wraps\nand has two paragraphs";

    assert_eq!(
        library.layout_runs(text, &[], &wrapping),
        library.layout(text, &wrapping)
    );
}

#[test]
fn a_run_that_is_kept_together_moves_to_the_next_line_whole() {
    let (library, regular, _) = library();
    let text = "aaa bbb ccc";
    let mut narrow = options(regular);

    // Room for "aaa bbb" and not for the whole.
    narrow.max_width = Some(width_of(&library, regular, "aaa bbb") + 1.0);

    let lines = |keep: bool| {
        let mut run = StyledRun::new(4..11, regular);
        run.keep_together = keep;

        let layout = library.layout_runs(text, &[run], &narrow).unwrap();

        layout
            .lines()
            .iter()
            .map(|line| line.end_byte)
            .collect::<Vec<_>>()
    };

    // Without it the line breaks after "bbb ", and with it the chip goes down whole.
    assert_eq!(lines(false), [8, 11]);
    assert_eq!(lines(true), [4, 11]);
}

#[test]
fn a_run_wider_than_the_line_still_breaks_inside_and_makes_no_empty_line() {
    let (library, regular, _) = library();
    let mut run = StyledRun::new(0..11, regular);
    run.keep_together = true;

    let mut narrow = options(regular);
    narrow.max_width = Some(30.0);

    let layout = library.layout_runs("Hello world", &[run], &narrow).unwrap();

    assert!(layout.lines().len() > 1);
    assert!(layout.lines().iter().all(|line| !line.glyphs.is_empty()));
}

#[test]
fn a_placeholder_is_one_glyph_of_the_width_asked_that_nothing_draws() {
    let (library, regular, _) = library();
    let mut run = StyledRun::new(1..4, regular);
    run.placeholder = Some(2.0);

    let layout = library
        .layout_runs("a:-bc", &[run], &options(regular))
        .unwrap();
    let glyphs = &layout.lines()[0].glyphs;

    // The three characters of the run are one glyph.
    assert_eq!(glyphs.len(), 3);
    assert!(glyphs[1].placeholder && !glyphs[0].placeholder && !glyphs[2].placeholder);
    assert_eq!(glyphs[1].run, 1);
    assert!((glyphs[1].advance - 2.0 * SIZE).abs() < 1e-4);
    assert_eq!(glyphs[1].cluster, 1);
    assert_eq!(glyphs[2].cluster, 4);
    assert_eq!(glyphs[2].run, 0);
}

#[test]
fn a_placeholder_that_stands_for_a_space_is_not_one_and_a_bad_width_is_none() {
    let (library, regular, _) = library();

    for ems in [f32::NAN, f32::INFINITY, -3.0] {
        let mut run = StyledRun::new(1..2, regular);
        run.placeholder = Some(ems);

        let layout = library
            .layout_runs("a b", &[run], &options(regular))
            .unwrap();
        let glyph = layout.lines()[0].glyphs[1];

        assert!(glyph.placeholder && !glyph.is_space, "{ems}");
        assert_eq!(glyph.advance, 0.0, "{ems}");
    }
}

#[test]
fn lines_are_as_high_as_the_tallest_font_in_use() {
    let (mut library, regular, _) = library();
    let primary = library
        .register(
            include_bytes!("../tests/data/Primary.ttf").as_slice(),
            0,
            FontDescription {
                family: "Primary".into(),
                weight: Weight::REGULAR,
                italic: false,
            },
        )
        .unwrap();

    let own = library.metrics(primary).unwrap().line_height(SIZE);
    let noto = library.metrics(regular).unwrap().line_height(SIZE);

    assert!(
        (own - noto).abs() > 0.5,
        "the two fonts differ: {own} {noto}"
    );

    let run = StyledRun::new(1..2, regular);
    let layout = library
        .layout_runs("ab", &[run], &options(primary))
        .unwrap();

    assert!((layout.line_height() - own.max(noto)).abs() < 1e-3);

    let without = library.layout("ab", &options(primary)).unwrap();

    assert!((without.line_height() - own).abs() < 1e-3);
}

#[test]
fn a_run_across_a_line_break_goes_on_into_the_next_paragraph() {
    let (library, regular, bold) = library();
    let runs = [StyledRun::new(1..4, bold)];

    let layout = library
        .layout_runs("ab\ncd", &runs, &options(regular))
        .unwrap();
    let runs_of = |line: usize| {
        layout.lines()[line]
            .glyphs
            .iter()
            .map(|g| g.run)
            .collect::<Vec<_>>()
    };

    assert_eq!(runs_of(0), [0, 1]);
    assert_eq!(runs_of(1), [1, 0]);
}

#[test]
fn caret_stops_and_hit_testing_are_the_same_across_the_edge_of_a_run() {
    let (library, regular, bold) = library();
    let runs = [StyledRun::new(2..4, bold)];

    let layout = library
        .layout_runs("abcd", &runs, &options(regular))
        .unwrap();
    let stops: Vec<usize> = layout.caret_stops().iter().map(|s| s.byte).collect();

    assert_eq!(stops, [0, 1, 2, 3, 4]);

    let edge = width_of(&library, regular, "ab");

    assert!((layout.caret_stops()[2].x - edge).abs() < 1e-3);

    // Just before the edge is the stop at 2, and just after it the stop at 3 is nearer than 2.
    let near = |x: f32| layout.offset_at(Point::new(x, 1.0), 200.0, TextAlignment::Leading);

    assert_eq!(near(edge - 0.5), 2);
    assert_eq!(near(edge + width_of(&library, bold, "c") - 0.5), 3);
}

#[test]
fn runs_that_are_out_of_the_text_empty_overlapping_or_inside_a_character_do_not_panic() {
    let (library, regular, bold) = library();
    // The accent takes two bytes, 1 and 2.
    let text = "h\u{e9}llo";
    let backwards = (4, 3);
    let runs = [
        StyledRun::new(0..3, bold),
        // Overlaps the first, so it is left out.
        StyledRun::new(1..4, bold),
        // Beyond the text: empty once clamped.
        StyledRun::new(50..60, bold),
        // Backwards.
        StyledRun::new(backwards.0..backwards.1, bold),
    ];

    let layout = library.layout_runs(text, &runs, &options(regular)).unwrap();
    let numbers: Vec<u32> = layout.lines()[0].glyphs.iter().map(|g| g.run).collect();

    assert_eq!(numbers, [1, 1, 0, 0, 0]);

    // A run that ends inside the accent ends before it.
    let cut = [StyledRun::new(0..2, bold)];
    let layout = library.layout_runs(text, &cut, &options(regular)).unwrap();
    let numbers: Vec<u32> = layout.lines()[0].glyphs.iter().map(|g| g.run).collect();

    assert_eq!(numbers, [1, 0, 0, 0, 0]);
}

#[test]
fn a_glyph_is_found_only_where_one_is() {
    let (library, regular, _) = library();
    let layout = library.layout("ab\ncd", &options(regular)).unwrap();
    let line = layout.line_height();
    let a = width_of(&library, regular, "a");
    let found = |x: f32, y: f32| layout.glyph_at(Point::new(x, y), 100.0, TextAlignment::Leading);

    assert_eq!(found(a / 2.0, line / 2.0).map(|g| g.cluster), Some(0));
    assert_eq!(found(a + 0.1, line / 2.0).map(|g| g.cluster), Some(1));
    assert_eq!(found(a / 2.0, line * 1.5).map(|g| g.cluster), Some(3));

    // Below the text, above it, left of it, past the end of the line, and not a number.
    assert!(found(1.0, line * 2.5).is_none());
    assert!(found(1.0, -1.0).is_none());
    assert!(found(-1.0, line / 2.0).is_none());
    assert!(found(90.0, line / 2.0).is_none());
    assert!(found(f32::NAN, 1.0).is_none());

    // A centred line is found where it is.
    let centred = |x: f32| layout.glyph_at(Point::new(x, 1.0), 100.0, TextAlignment::Center);
    let offset = (100.0 - layout.lines()[0].width) / 2.0;

    assert!(centred(1.0).is_none());
    assert_eq!(centred(offset + 1.0).map(|g| g.cluster), Some(0));
}
