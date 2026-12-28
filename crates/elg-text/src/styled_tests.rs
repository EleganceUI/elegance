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
    run.placeholder = Some(Placeholder::wide(2.0 * SIZE));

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

    for width in [f32::NAN, f32::INFINITY, -3.0] {
        let mut run = StyledRun::new(1..2, regular);
        run.placeholder = Some(Placeholder::wide(width));

        let layout = library
            .layout_runs("a b", &[run], &options(regular))
            .unwrap();
        let glyph = layout.lines()[0].glyphs[1];

        assert!(glyph.placeholder && !glyph.is_space, "{width}");
        assert_eq!(glyph.advance, 0.0, "{width}");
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

/// A run over `range` that is the room of something `width` by `height`.
fn room(range: std::ops::Range<usize>, font: FontId, placeholder: Placeholder) -> StyledRun {
    StyledRun {
        placeholder: Some(placeholder),
        ..StyledRun::new(range, font)
    }
}

#[test]
fn a_run_at_a_larger_size_is_wider_and_makes_only_its_own_line_higher() {
    let (library, regular, _) = library();
    let text = "small\nBIG small\nsmall";
    let run = StyledRun {
        size: Some(2.0 * SIZE),
        ..StyledRun::new(6..9, regular)
    };
    let layout = library
        .layout_runs(text, &[run], &options(regular))
        .unwrap();
    let plain = library.layout(text, &options(regular)).unwrap();
    let lines = layout.lines();

    assert!(lines[1].glyphs[..3].iter().all(|g| g.size == 2.0 * SIZE));
    assert!(lines[1].glyphs[3..].iter().all(|g| g.size == SIZE));

    let big = library.shape(regular, "BIG", 2.0 * SIZE).unwrap().width();
    let width = big + width_of(&library, regular, " small");

    assert!((lines[1].width - width).abs() < 1e-3);

    // The first and the last line are as high as they are without it, and the last is lower.
    let height = plain.line_height();

    assert_eq!(lines[0].bounds, plain.lines()[0].bounds);
    assert!((lines[1].bounds.height - 2.0 * height).abs() < 1e-3);
    assert!((lines[1].bounds.ascent - 2.0 * plain.ascent()).abs() < 1e-3);
    assert_eq!(lines[2].bounds.height, height);
    assert!((lines[2].bounds.top - 3.0 * height).abs() < 1e-3);
    assert!((layout.height() - 4.0 * height).abs() < 1e-3);
    assert!((layout.last_baseline() - (3.0 * height + plain.ascent())).abs() < 1e-3);
}

#[test]
fn a_run_at_a_smaller_size_leaves_the_line_as_high_as_the_text() {
    let (library, regular, _) = library();
    let run = StyledRun {
        size: Some(SIZE / 2.0),
        ..StyledRun::new(0..5, regular)
    };
    let layout = library
        .layout_runs("small", &[run], &options(regular))
        .unwrap();
    let plain = library.layout("small", &options(regular)).unwrap();

    assert_eq!(layout.lines()[0].bounds, plain.lines()[0].bounds);
    assert!((layout.width() - plain.width() / 2.0).abs() < 1e-3);
}

#[test]
fn a_run_has_the_tracking_it_asks_for_and_the_rest_that_of_the_text() {
    let (library, regular, _) = library();
    let run = StyledRun {
        tracking: Some(5.0),
        ..StyledRun::new(0..2, regular)
    };
    let mut tracked = options(regular);
    tracked.tracking = 1.0;

    let layout = library.layout_runs("abcd", &[run], &tracked).unwrap();
    let plain = library.layout("abcd", &options(regular)).unwrap();
    let added: Vec<f32> = layout.lines()[0]
        .glyphs
        .iter()
        .zip(&plain.lines()[0].glyphs)
        .map(|(tracked, plain)| (tracked.advance - plain.advance).round())
        .collect();

    assert_eq!(added[..3], [5.0, 5.0, 1.0]);
}

/// An item of a list in five lines, whose lines after the first hang below the end of its number, cut to
/// `limit` lines in `mode`.
fn cut_item(
    library: &FontLibrary,
    font: FontId,
    limit: usize,
    mode: TruncationMode,
    direction: TextDirection,
) -> TextLayout {
    let mark = StyledRun {
        hangs: true,
        ..StyledRun::new(0..4, font)
    };
    let mut options = options(font);

    options.max_width = Some(WIDE);
    options.direction = direction;

    let text = "10. aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii";
    let whole = library
        .layout_runs(text, std::slice::from_ref(&mark), &options)
        .unwrap();

    assert_eq!(whole.lines().len(), 5);

    options.line_limit = Some(limit);
    options.truncation_mode = mode;

    library.layout_runs(text, &[mark], &options).unwrap()
}

const WIDE: f32 = 116.0;

/// The left of the first and the right of the last glyph of a line that is seen, with those of the ellipsis.
fn edges(line: &Line) -> (f32, f32) {
    let glyphs = || {
        line.glyphs
            .iter()
            .chain(&line.ellipsis)
            .filter(|g| !g.is_space)
    };

    (
        glyphs().map(|g| g.x).fold(f32::INFINITY, f32::min),
        glyphs().map(|g| g.x + g.advance).fold(0.0, f32::max),
    )
}

#[test]
fn a_line_that_hangs_does_so_wherever_the_text_is_cut() {
    use TruncationMode::{Head, Middle, Tail};

    let (library, regular, _) = library();
    let indent = width_of(&library, regular, "10. ");

    for (mode, limit, cut) in [
        (Tail, 2, 1),
        (Tail, 3, 2),
        (Head, 2, 0),
        (Head, 3, 0),
        (Middle, 2, 1),
        (Middle, 3, 1),
        (Middle, 4, 2),
    ] {
        let layout = cut_item(&library, regular, limit, mode, TextDirection::Auto);

        assert_eq!(layout.lines().len(), limit, "{mode:?} {limit}");

        for (index, line) in layout.lines().iter().enumerate() {
            let what = format!("line {index} of {limit}, {mode:?}");
            let is_first = line.glyphs[0].cluster == 0;
            let (left, right) = edges(line);

            assert_eq!(line.ellipsis.is_empty(), index != cut, "{what}");
            assert!(
                (left - if is_first { 0.0 } else { indent }).abs() < 1e-3,
                "{what} begins at {left} and not at {indent}"
            );
            assert!(right <= WIDE + 0.02, "{what} ends at {right}");
            assert!(
                (line.width - right).abs() < 1e-3,
                "{what} is {} wide and ends at {right}",
                line.width
            );
        }
    }
}

#[test]
fn a_cut_line_that_is_read_to_the_left_hangs_on_the_right() {
    let (library, regular, _) = library();
    let indent = width_of(&library, regular, "10. ");

    for (mode, limit, cut) in [
        (TruncationMode::Tail, 2, 1),
        (TruncationMode::Head, 2, 0),
        (TruncationMode::Middle, 3, 1),
    ] {
        let layout = cut_item(&library, regular, limit, mode, TextDirection::RightToLeft);
        let line = &layout.lines()[cut];
        let glyphs = line.glyphs.iter().chain(&line.ellipsis);
        let last = line.glyphs.iter().max_by_key(|glyph| glyph.cluster);
        // A space at the end of a line is not part of its width.
        let space = last
            .filter(|glyph| glyph.is_space)
            .map_or(0.0, |g| g.advance);
        let seen = glyphs.map(|glyph| glyph.advance).sum::<f32>() - space;

        assert!(!line.ellipsis.is_empty(), "{mode:?}");
        assert!(edges(line).0 < space + 1e-3, "{mode:?}: {line:?}");
        assert!(
            (line.width - indent - seen).abs() < 1e-3,
            "{mode:?}: {} wide with {seen} to see",
            line.width
        );
        assert!(line.width <= WIDE + 0.02, "{mode:?}: {}", line.width);
    }
}

#[test]
fn a_mark_without_a_width_hangs_nothing() {
    let (library, regular, _) = library();
    let mark = StyledRun {
        hangs: true,
        tracking: Some(-100.0),
        ..StyledRun::new(0..4, regular)
    };
    let mut narrow = options(regular);

    narrow.max_width = Some(60.0);

    let layout = library
        .layout_runs("10. aaaa bbbb cccc", &[mark], &narrow)
        .unwrap();

    assert!(layout.lines().len() > 1);

    for line in layout.lines() {
        assert!(edges(line).0 >= 0.0 && line.width <= 60.02, "{line:?}");
    }
}

#[test]
fn a_character_is_as_wide_as_what_is_drawn_of_it_in_both_directions() {
    let (library, regular, _) = library();
    // Digits in Hebrew are read to the right, so that the direction changes twice in the last two.
    for text in [
        "office 12",
        "abc \u{05D0}\u{05D1}\u{05D2} xyz",
        "abc \u{05D0}\u{05D1}\u{05D2} 123",
        "\u{05D0}\u{05D1} abc \u{05D2}",
    ] {
        let layout = library.layout(text, &options(regular)).unwrap();
        let stops = layout.caret_stops();
        let mut places: Vec<(f32, f32)> = (0..stops.len() - 1)
            .map(|index| {
                let ends = stops[index].x + layout.character_width(index);

                (stops[index].x.min(ends), stops[index].x.max(ends))
            })
            .collect();

        places.sort_by(|a, b| a.0.total_cmp(&b.0));

        // They are side by side, from one end of the line to the other.
        assert_eq!(places[0].0, 0.0, "{text}");
        assert!(
            places
                .windows(2)
                .all(|pair| pair[0].1 > pair[0].0 && (pair[0].1 - pair[1].0).abs() < 1e-3),
            "{text}: {places:?}"
        );
        assert!((places.last().unwrap().1 - layout.width()).abs() < 1e-3);
        assert_eq!(layout.character_width(stops.len() - 1), 0.0);
        assert_eq!(layout.character_width(usize::MAX), 0.0);
    }
}

#[test]
fn a_placeholder_that_is_higher_than_the_text_makes_its_line_higher_and_no_other() {
    let (library, regular, _) = library();
    let text = "ab\nc-d\nef";
    let plain = library.layout(text, &options(regular)).unwrap();
    let height = plain.line_height();
    let box_of = |placeholder| {
        library
            .layout_runs(text, &[room(4..5, regular, placeholder)], &options(regular))
            .unwrap()
    };

    // Without a baseline it is in the middle of the text.
    let layout = box_of(Placeholder {
        width: 10.0,
        height: height + 20.0,
        baseline: None,
    });
    let bounds = layout.lines()[1].bounds;

    assert_eq!(layout.lines()[0].bounds, plain.lines()[0].bounds);
    assert!((bounds.height - (height + 20.0)).abs() < 1e-3);
    assert!((bounds.ascent - (plain.ascent() + 10.0)).abs() < 1e-3);
    assert!((bounds.text_top - 10.0).abs() < 1e-3);
    assert!((bounds.text_height - height).abs() < 1e-3);
    assert!((layout.line_top(2) - (2.0 * height + 20.0)).abs() < 1e-3);

    // With one it stands on the baseline of the line, which grows only where it is too small.
    let layout = box_of(Placeholder {
        width: 10.0,
        height: plain.ascent() + 30.0,
        baseline: Some(plain.ascent() + 30.0),
    });
    let bounds = layout.lines()[1].bounds;

    assert!((bounds.ascent - (plain.ascent() + 30.0)).abs() < 1e-3);
    assert!((bounds.height - (height + 30.0)).abs() < 1e-3);
}

#[test]
fn a_placeholder_that_fits_the_line_leaves_the_layout_as_it_is() {
    let (library, regular, _) = library();
    let text = "ab\nc-d\nef";
    let plain = library.layout(text, &options(regular)).unwrap();
    let small = Placeholder {
        width: 10.0,
        height: 4.0,
        baseline: Some(3.0),
    };
    let layout = library
        .layout_runs(text, &[room(4..5, regular, small)], &options(regular))
        .unwrap();
    let bounds = |layout: &TextLayout| -> Vec<LineBounds> {
        layout.lines().iter().map(|line| line.bounds).collect()
    };

    assert_eq!(bounds(&layout), bounds(&plain));
}

#[test]
fn presses_carets_and_selections_follow_lines_of_different_heights() {
    let (library, regular, _) = library();
    let text = "ab\nc-d\nef";
    let tall = Placeholder {
        width: 10.0,
        height: 100.0,
        baseline: None,
    };
    let layout = library
        .layout_runs(text, &[room(4..5, regular, tall)], &options(regular))
        .unwrap();
    let height = layout.line_height();
    let at = |y: f32| layout.offset_at(Point::new(0.0, y), 200.0, TextAlignment::Leading);
    let glyph = |x: f32, y: f32| {
        layout
            .glyph_at(Point::new(x, y), 200.0, TextAlignment::Leading)
            .map(|glyph| glyph.cluster)
    };

    assert_eq!(at(height / 2.0), 0);
    assert_eq!(at(height + 1.0), 3);
    assert_eq!(at(height + 99.0), 3);
    assert_eq!(at(height + 101.0), 7);
    assert_eq!(at(1000.0), 7);
    assert_eq!(glyph(1.0, height + 99.0), Some(3));
    assert_eq!(glyph(1.0, height + 101.0), Some(7));
    assert_eq!(glyph(1.0, 2.0 * height + 101.0), None);

    let rects = layout.selection_rects(0, 8, text, 200.0, TextAlignment::Leading, SIZE);
    let extents: Vec<(f32, f32)> = rects.iter().map(|rect| (rect.y, rect.height)).collect();

    assert_eq!(
        extents,
        [(0.0, height), (height, 100.0), (height + 100.0, height)]
    );
}

#[test]
fn only_the_lines_whose_heights_fit_the_room_are_shown() {
    let (library, regular, _) = library();
    let text = "ab\nc-d\nef\ngh";
    let tall = Placeholder {
        width: 10.0,
        height: 100.0,
        baseline: None,
    };
    let lines = |max_height: f32| {
        let mut limited = options(regular);
        limited.max_height = Some(max_height);

        library
            .layout_runs(text, &[room(4..5, regular, tall)], &limited)
            .unwrap()
            .lines()
            .len()
    };
    let height = library
        .layout(text, &options(regular))
        .unwrap()
        .line_height();

    assert_eq!(lines(height + 99.0), 1);
    assert_eq!(lines(height + 100.0), 2);
    assert_eq!(lines(2.0 * height + 100.0), 3);
    assert_eq!(lines(1.0), 1);
}

#[test]
fn a_line_breaks_after_a_placeholder_but_not_before_the_full_stop_behind_it() {
    let (library, regular, _) = library();
    let word = width_of(&library, regular, "ab ");
    let ends = |text: &str, spare: f32| {
        let mut narrow = options(regular);
        narrow.max_width = Some(word + 10.0 + spare);

        library
            .layout_runs(
                text,
                &[room(3..4, regular, Placeholder::wide(10.0))],
                &narrow,
            )
            .unwrap()
            .lines()
            .iter()
            .map(|line| line.end_byte)
            .collect::<Vec<_>>()
    };

    // The word behind it goes to the next line alone, and a full stop takes it along.
    assert_eq!(ends("ab -cd", 1.0), [4, 6]);
    assert_eq!(ends("ab -.", 1.0), [3, 5]);
    assert_eq!(ends("ab -.", 20.0), [5]);
}
