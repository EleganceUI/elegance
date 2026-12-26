//! Tests of laying text out, on the Noto Sans subsets.

use crate::tests::library;
use crate::*;
use elg_geometry::Point;

const SIZE: f32 = 16.0;

fn options(font: FontId) -> LayoutOptions {
    LayoutOptions::new(font, SIZE)
}

/// The text of a line, from the byte offsets of its glyphs.
fn line_text<'a>(text: &'a str, layout: &TextLayout, index: usize) -> &'a str {
    let line = &layout.lines()[index];
    let first = line.glyphs.first().map_or(line.end_byte, |g| g.cluster);

    &text[first..line.end_byte]
}

#[test]
fn text_that_fits_is_one_line_as_wide_as_it_shapes() {
    let (library, regular, _) = library();

    let layout = library.layout("Hello world", &options(regular)).unwrap();
    let shaped = library.shape(regular, "Hello world", SIZE).unwrap();

    assert_eq!(layout.lines().len(), 1);
    assert!((layout.width() - shaped.width()).abs() < 1e-3);

    let metrics = library.metrics(regular).unwrap();

    assert!((layout.height() - metrics.line_height(SIZE)).abs() < 1e-3);
    assert!((layout.ascent() - metrics.ascent * SIZE).abs() < 1e-3);
}

#[test]
fn empty_text_and_line_breaks_make_empty_lines() {
    let (library, regular, _) = library();

    let empty = library.layout("", &options(regular)).unwrap();
    assert_eq!(empty.lines().len(), 1);
    assert_eq!(empty.width(), 0.0);
    assert_eq!(empty.caret_stops().len(), 1);

    let with_gaps = library.layout("a\n\nb\n", &options(regular)).unwrap();
    assert_eq!(with_gaps.lines().len(), 4, "a, empty, b, empty");

    let crlf = library.layout("a\r\nb", &options(regular)).unwrap();
    assert_eq!(crlf.lines().len(), 2);
    assert_eq!(
        crlf.lines()[0].glyphs.len(),
        1,
        "the carriage return is not a glyph"
    );
}

#[test]
fn a_narrow_width_wraps_at_spaces_and_every_line_fits() {
    let (library, regular, _) = library();
    let text = "the quick brown fox jumps over the lazy dog";

    let wide = library.layout(text, &options(regular)).unwrap();
    let narrow_width = wide.width() / 3.0;

    let mut narrow_options = options(regular);
    narrow_options.max_width = Some(narrow_width);

    let narrow = library.layout(text, &narrow_options).unwrap();

    assert!(narrow.lines().len() >= 3);

    for line in narrow.lines() {
        assert!(
            line.width <= narrow_width + FIT_TOLERANCE,
            "{} against {narrow_width}",
            line.width
        );
    }

    // Every line but the last ends at a word boundary.
    for index in 0..narrow.lines().len() - 1 {
        let shown = line_text(text, &narrow, index);

        assert!(shown.ends_with(' '), "{shown:?}");
    }
}

#[test]
fn text_laid_out_at_its_own_width_stays_on_one_line() {
    let (library, regular, _) = library();
    let text = "measure then lay out";

    let natural = library.layout(text, &options(regular)).unwrap();

    let mut again = options(regular);
    again.max_width = Some(natural.width());

    let fitted = library.layout(text, &again).unwrap();

    assert_eq!(fitted.lines().len(), 1);
}

#[test]
fn a_height_or_a_line_limit_cuts_the_text_with_an_ellipsis() {
    let (library, regular, _) = library();
    let text = "one two three four five six seven eight nine ten eleven twelve";

    let mut limited = options(regular);
    limited.max_width = Some(120.0);
    limited.line_limit = Some(1);

    let layout = library.layout(text, &limited).unwrap();
    let line = &layout.lines()[0];

    assert_eq!(layout.lines().len(), 1);
    assert!(!line.ellipsis.is_empty());
    assert!(
        line.width <= 120.0 + FIT_TOLERANCE,
        "the ellipsis fits: {}",
        line.width
    );
    assert!(
        !line.glyphs.last().unwrap().is_space,
        "no space sits before the ellipsis"
    );

    // A height that holds two lines of text allows two.
    let line_height = library.metrics(regular).unwrap().line_height(SIZE);

    let mut tall = options(regular);
    tall.max_width = Some(120.0);
    tall.max_height = Some(line_height * 2.0 + 1.0);

    let two = library.layout(text, &tall).unwrap();

    assert_eq!(two.lines().len(), 2);
    assert!(!two.lines()[1].ellipsis.is_empty());
    assert!(two.lines()[0].ellipsis.is_empty());

    // Less than a line of height still shows one.
    tall.max_height = Some(1.0);

    assert_eq!(library.layout(text, &tall).unwrap().lines().len(), 1);
}

#[test]
fn an_exact_fit_has_no_ellipsis_and_unlimited_width_cuts_only_at_the_limit() {
    let (library, regular, _) = library();

    let mut exact = options(regular);
    exact.line_limit = Some(2);

    let fits = library.layout("one\ntwo", &exact).unwrap();

    assert_eq!(fits.lines().len(), 2);
    assert!(fits.lines().iter().all(|line| line.ellipsis.is_empty()));

    // With no width to wrap at, the first paragraph stays whole and the ellipsis follows it.
    let mut cut = options(regular);
    cut.line_limit = Some(1);

    let first_only = library.layout("one\ntwo", &cut).unwrap();
    let line = &first_only.lines()[0];

    assert_eq!(first_only.lines().len(), 1);
    assert_eq!(line.glyphs.len(), 3);
    assert!(!line.ellipsis.is_empty());

    let natural = library.shape(regular, "one", SIZE).unwrap().width();

    assert!(line.width > natural, "the ellipsis adds its own width");
}

#[test]
fn alignment_moves_each_line_by_a_share_of_the_spare_width() {
    let (library, regular, _) = library();

    let layout = library.layout("mm\nmmmm", &options(regular)).unwrap();
    let frame_width = layout.width() + 20.0;

    let first = layout.lines()[0].width;
    let second = layout.lines()[1].width;

    assert!(first < second);

    let leading = layout.line_offset(0, frame_width, TextAlignment::Leading);
    let center = layout.line_offset(0, frame_width, TextAlignment::Center);
    let trailing = layout.line_offset(0, frame_width, TextAlignment::Trailing);

    assert_eq!(leading, 0.0);
    assert!((center - (frame_width - first) / 2.0).abs() < 1e-3);
    assert!((trailing - (frame_width - first)).abs() < 1e-3);

    let longest_trailing = layout.line_offset(1, frame_width, TextAlignment::Trailing);

    assert!(
        (longest_trailing - 20.0).abs() < 1e-3,
        "the widest line ends at the frame's edge"
    );
}

#[test]
fn baselines_snap_to_whole_device_pixels() {
    let (library, regular, _) = library();
    let layout = library.layout("a\nb", &options(regular)).unwrap();

    let at_one = layout.baseline(1, 3.3, 1.0);
    assert_eq!(at_one, at_one.round());

    let at_two = layout.baseline(1, 3.3, 2.0);
    assert!((at_two * 2.0 - (at_two * 2.0).round()).abs() < 1e-4);

    let unsnapped = layout.baseline(0, 3.3, 0.0);
    assert!(
        (unsnapped - (3.3 + layout.ascent())).abs() < 1e-4,
        "a bad scale does not snap"
    );
}

#[test]
fn the_caret_stops_at_every_cluster_and_at_the_end() {
    let (library, regular, _) = library();
    let layout = library.layout("Hello", &options(regular)).unwrap();

    let stops = layout.caret_stops();
    let bytes: Vec<usize> = stops.iter().map(|stop| stop.byte).collect();

    assert_eq!(bytes, [0, 1, 2, 3, 4, 5]);
    assert_eq!(stops[0].x, 0.0);
    assert!(stops.windows(2).all(|pair| pair[1].x > pair[0].x));
    assert!((stops[5].x - layout.width()).abs() < 1e-3);
}

#[test]
fn a_wrapped_line_ends_with_a_stop_and_the_next_starts_after_the_skipped_space() {
    let (library, regular, _) = library();
    let text = "aaaa bbbb";

    // Wide enough for either word on its own, too narrow for both.
    let first_word = library.shape(regular, "aaaa", SIZE).unwrap().width();
    let second_word = library.shape(regular, "bbbb", SIZE).unwrap().width();

    let mut narrow = options(regular);
    narrow.max_width = Some(first_word.max(second_word) + 1.0);

    let layout = library.layout(text, &narrow).unwrap();

    assert_eq!(layout.lines().len(), 2);

    let on_first: Vec<usize> = layout
        .caret_stops()
        .iter()
        .filter(|s| s.line == 0)
        .map(|s| s.byte)
        .collect();
    let on_second: Vec<usize> = layout
        .caret_stops()
        .iter()
        .filter(|s| s.line == 1)
        .map(|s| s.byte)
        .collect();

    // The hanging space has a stop; the second line starts after it.
    assert_eq!(on_first, [0, 1, 2, 3, 4, 5]);
    assert_eq!(on_second[0], 5);
    assert_eq!(*on_second.last().unwrap(), 9);
}

#[test]
fn a_point_finds_the_nearest_stop_on_the_line_its_height_is_on() {
    let (library, regular, _) = library();
    let layout = library.layout("Hello\nworld", &options(regular)).unwrap();

    let stops: Vec<CaretStop> = layout
        .caret_stops()
        .iter()
        .copied()
        .filter(|s| s.line == 0)
        .collect();
    let frame_width = layout.width();
    let height = layout.line_height();

    let between = |a: usize, b: usize| (stops[a].x + stops[b].x) / 2.0;
    let find =
        |x: f32, y: f32| layout.offset_at(Point::new(x, y), frame_width, TextAlignment::Leading);

    // Just left of the middle of 'e' is before it, just right of it after it.
    assert_eq!(find(between(1, 2) - 0.5, 1.0), 1);
    assert_eq!(find(between(1, 2) + 0.5, 1.0), 2);

    // Left of the text and right of it, on either line.
    assert_eq!(find(-50.0, 1.0), 0);
    assert_eq!(find(500.0, 1.0), 5);
    assert_eq!(find(-50.0, height + 1.0), 6);
    assert_eq!(find(500.0, height + 1.0), 11);

    // Above the text is the first line, below it the last.
    assert_eq!(find(500.0, -30.0), 5);
    assert_eq!(find(500.0, 500.0), 11);
    assert_eq!(find(f32::NAN, f32::NAN), 0);
}

#[test]
fn a_point_is_found_against_the_alignment_offset() {
    let (library, regular, _) = library();
    let layout = library.layout("mm\nmmmm", &options(regular)).unwrap();

    let frame_width = layout.width();
    let offset = layout.line_offset(0, frame_width, TextAlignment::Center);

    assert!(offset > 0.0);

    let middle = frame_width / 2.0;
    let at = |x: f32| layout.offset_at(Point::new(x, 1.0), frame_width, TextAlignment::Center);

    assert_eq!(
        at(middle),
        1,
        "the middle of the frame is between the two letters"
    );
    assert_eq!(at(frame_width + 10.0), 2);
    assert_eq!(at(-10.0), 0);
}

#[test]
fn snapping_a_byte_goes_to_the_nearest_stop_in_the_direction_asked() {
    let (library, regular, _) = library();

    let mut limited = options(regular);
    limited.max_width = Some(60.0);
    limited.line_limit = Some(1);

    let text = "one two three four five";
    let layout = library.layout(text, &limited).unwrap();

    let last = layout.caret_stops().last().unwrap().byte;

    assert!(last < text.len(), "the cut text has no stops");
    assert_eq!(
        layout.snapped(text.len(), true),
        last,
        "past the end clamps to the last stop"
    );
    assert_eq!(layout.snapped(text.len(), false), last);
    assert_eq!(layout.snapped(0, true), 0);
}

#[test]
fn a_selection_is_one_rectangle_per_line_and_a_line_break_adds_a_sliver() {
    let (library, regular, _) = library();
    let text = "Hello\nworld";
    let layout = library.layout(text, &options(regular)).unwrap();

    let frame_width = layout.width();
    let height = layout.line_height();
    let rects = |start, end| {
        layout.selection_rects(start, end, text, frame_width, TextAlignment::Leading, SIZE)
    };

    // All of the first line, without its break: the rectangle spans to the line's end.
    let inside = rects(0, 5);

    assert_eq!(inside.len(), 1);
    assert_eq!(inside[0].y, 0.0);
    assert_eq!(inside[0].height, height);
    assert!((inside[0].width - layout.lines()[0].width).abs() < 1e-3);

    // Taking in the break makes it a little wider.
    let with_break = rects(0, 6);

    assert_eq!(with_break.len(), 2 - 1);
    assert!((with_break[0].width - inside[0].width - SIZE * 0.3).abs() < 1e-3);

    // Across both lines there is a rectangle for each.
    let both = rects(2, 9);

    assert_eq!(both.len(), 2);
    assert_eq!(both[1].y, height);

    // An empty selection draws nothing.
    assert!(rects(3, 3).is_empty());
}

#[test]
fn unknown_fonts_and_bad_options_do_not_panic() {
    let (library, regular, _) = library();

    assert!(
        library
            .layout("x", &LayoutOptions::new(FontId(9), SIZE))
            .is_none()
    );

    for size in [0.0, -3.0, f32::NAN, f32::INFINITY] {
        let layout = library
            .layout("some text", &LayoutOptions::new(regular, size))
            .unwrap();

        assert!(!layout.lines().is_empty());
        assert_eq!(layout.width(), 0.0);
    }

    for width in [f32::NAN, -5.0, 0.0] {
        let mut odd = options(regular);
        odd.max_width = Some(width);

        let layout = library.layout("some text", &odd).unwrap();

        assert!(!layout.lines().is_empty());
    }
}

#[test]
fn text_laid_out_at_many_widths_is_shaped_once_and_wraps_as_if_it_were_new() {
    let (library, regular, _) = library();
    let text = "A line of words that wraps at a narrow width and not at a wide one";

    for width in [60.0, 90.0, 120.0, 200.0, 400.0, 90.0] {
        let mut sized = options(regular);

        sized.max_width = Some(width);

        let layout = library.layout(text, &sized).unwrap();

        // A library that never saw the text shapes it for itself.
        let (fresh, fresh_regular, _) = crate::tests::library();
        let mut fresh_options = options(fresh_regular);

        fresh_options.max_width = Some(width);

        let expected = fresh.layout(text, &fresh_options).unwrap();

        assert_eq!(layout.lines().len(), expected.lines().len(), "at {width}");
        assert_eq!(layout.size(), expected.size(), "at {width}");

        for index in 0..layout.lines().len() {
            assert_eq!(
                line_text(text, &layout, index),
                line_text(text, &expected, index)
            );
        }
    }

    assert_eq!(library.shaping.len(), 1, "one paragraph, shaped once");
}

#[test]
fn what_was_shaped_is_forgotten_when_a_fallback_is_added() {
    let (mut library, regular, bold) = library();

    library.layout("Hello", &options(regular)).unwrap();
    assert_eq!(library.shaping.len(), 1);

    library.add_fallback(bold);

    assert_eq!(library.shaping.len(), 0, "text may be shaped otherwise now");
}

#[test]
fn text_cut_at_the_end_of_a_line_is_the_same_each_time_and_after_a_fallback_is_added() {
    let (mut library, regular, bold) = library();
    let text = "A line of words that is much too long to fit in a narrow width without being cut";
    let mut options = options(regular);

    options.max_width = Some(80.0);
    options.line_limit = Some(1);

    let first = library.layout(text, &options).unwrap();
    let again = library.layout(text, &options).unwrap();

    // The cut line ends in the ellipsis, and it is the same layout each time.
    assert_eq!(first, again);
    assert!(first.width() <= 80.5, "{}", first.width());
    assert_eq!(first.lines().len(), 1);

    // What shapes changed: the ellipsis is made again, and the layout is still the same text cut in the
    // same place (the fallback is a font that does not draw this text).
    library.add_fallback(bold);

    let after = library.layout(text, &options).unwrap();

    assert_eq!(first.lines().len(), after.lines().len());
    assert!((first.width() - after.width()).abs() < 0.01);
}

#[test]
fn many_more_texts_than_a_few_thousand_are_kept_shaped_and_not_shaped_again_in_each_pass() {
    let (library, regular, _) = library();
    let texts: Vec<String> = (0..9000)
        .map(|n| format!("text number {n} with some words"))
        .collect();

    for text in &texts {
        library.layout(text, &options(regular)).unwrap();
    }

    let kept = library.shaping.len();

    // All of them, as they all fit in what the memo holds (a third of its glyphs): the next pass shapes none.
    assert_eq!(kept, texts.len(), "only {kept} of {} are kept", texts.len());
}

#[test]
fn line_spacing_adds_vertical_gap_only_between_lines_and_keeps_hit_testing_and_selection_in_sync() {
    let (library, regular, _) = library();
    let base = library.layout("Hello", &options(regular)).unwrap();

    let mut spaced = options(regular);
    spaced.line_spacing = 10.0;

    // Single line has no trailing spacing below it.
    let one_line = library.layout("Hello", &spaced).unwrap();
    assert!((one_line.height() - base.height()).abs() < 1e-3);
    assert_eq!(one_line.line_spacing(), 10.0);
    assert!((one_line.line_step() - (base.line_height() + 10.0)).abs() < 1e-3);

    // Two lines add exactly one gap of 10pt between them.
    let text = "Hello\nworld";
    let two_lines = library.layout(text, &spaced).unwrap();
    let expected_height = 2.0 * base.line_height() + 10.0;
    assert!((two_lines.height() - expected_height).abs() < 1e-3);
    assert!(
        (two_lines.baseline(1, 0.0, 0.0)
            - two_lines.baseline(0, 0.0, 0.0)
            - (base.line_height() + 10.0))
            .abs()
            < 1e-3
    );

    // Clicking inside the 10pt gap misses glyphs (`glyph_at` is None), while `offset_at` splits
    // cleanly across the midpoint of the gap.
    let gap_top = base.line_height() + 1.0;
    let gap_bottom = base.line_height() + 9.0;
    assert!(
        two_lines
            .glyph_at(Point::new(5.0, gap_top), 200.0, TextAlignment::Leading)
            .is_none()
    );
    assert!(two_lines.offset_at(Point::new(5.0, gap_top), 200.0, TextAlignment::Leading) <= 5);
    assert!(two_lines.offset_at(Point::new(5.0, gap_bottom), 200.0, TextAlignment::Leading) >= 6);

    // Selection rects align to each line's top and box height.
    let rects = two_lines.selection_rects(0, text.len(), text, 200.0, TextAlignment::Leading, SIZE);
    assert_eq!(rects.len(), 2);
    assert!((rects[0].y - 0.0).abs() < 1e-3);
    assert!((rects[1].y - (base.line_height() + 10.0)).abs() < 1e-3);
    assert!((rects[1].height - base.line_height()).abs() < 1e-3);

    // `max_height` accounts for `line_spacing` when deciding how many lines fit.
    spaced.max_height = Some(expected_height - 1.0);
    let cut = library.layout(text, &spaced).unwrap();
    assert_eq!(cut.lines().len(), 1);
    assert!(!cut.lines()[0].ellipsis.is_empty());

    spaced.max_height = Some(expected_height);
    let fits = library.layout(text, &spaced).unwrap();
    assert_eq!(fits.lines().len(), 2);
}

#[test]
fn explicit_line_height_and_multiplier_center_baseline_with_symmetric_half_leading() {
    let (library, regular, _) = library();
    let natural = library.layout("Hello\nworld", &options(regular)).unwrap();

    let mut exact = options(regular);
    exact.line_height = Some(natural.line_height() + 12.0);
    let exact_layout = library.layout("Hello\nworld", &exact).unwrap();

    assert!((exact_layout.line_height() - (natural.line_height() + 12.0)).abs() < 1e-3);
    assert!((exact_layout.first_baseline() - (natural.first_baseline() + 6.0)).abs() < 1e-3);
    assert!(
        (exact_layout.last_baseline()
            - (exact_layout.first_baseline() + exact_layout.line_height()))
        .abs()
            < 1e-3
    );

    let mut mult = options(regular);
    mult.line_height_multiple = Some(1.5);
    let mult_layout = library.layout("Hello", &mult).unwrap();
    assert!((mult_layout.line_height() - natural.line_height() * 1.5).abs() < 1e-3);
    assert!(
        (mult_layout.first_baseline() - (natural.first_baseline() + natural.line_height() * 0.25))
            .abs()
            < 1e-3
    );

    // Explicit `line_height` takes precedence over `line_height_multiple`.
    mult.line_height = Some(30.0);
    let both = library.layout("Hello", &mult).unwrap();
    assert!((both.line_height() - 30.0).abs() < 1e-3);
}

#[test]
fn tracking_widens_between_clusters_without_phantom_trailing_width_and_updates_caret_stops() {
    let (library, regular, _) = library();
    let text = "ABCD";
    let plain = library.layout(text, &options(regular)).unwrap();

    let mut wide = options(regular);
    wide.tracking = 4.0;
    let tracked = library.layout(text, &wide).unwrap();

    // 4 clusters => 3 inter-cluster gaps of 4pt each = +12pt, with zero trailing tracking after D.
    assert!(
        (tracked.width() - (plain.width() + 12.0)).abs() < 1e-2,
        "plain={}, tracked={}",
        plain.width(),
        tracked.width()
    );
    let last_stop = tracked.caret_stops().last().unwrap();
    assert!(
        (last_stop.x - tracked.width()).abs() < 1e-2,
        "last caret stop should sit flush with line width"
    );

    // Wrapped line with hanging trailing space must not include tracking after its last visible glyph.
    let mut wrapped = options(regular);
    wrapped.tracking = 5.0;
    wrapped.max_width = Some(tracked.width() + 10.0);
    let multi = library.layout("ABCD EFGH", &wrapped).unwrap();
    assert_eq!(multi.lines().len(), 2);
    let abcd_only = library.layout("ABCD", &wrapped).unwrap();
    assert!(
        (multi.lines()[0].width - abcd_only.width()).abs() < 1e-2,
        "hanging space must not add trailing tracking: {} vs {}",
        multi.lines()[0].width,
        abcd_only.width()
    );

    // Negative tracking tightens without inverting glyph x positions or caret stops.
    let mut tight = options(regular);
    tight.tracking = -100.0;
    let clamped = library.layout("ABCD", &tight).unwrap();
    for pair in clamped.caret_stops().windows(2) {
        assert!(
            pair[1].x >= pair[0].x,
            "stops must stay monotonic: {pair:?}"
        );
    }

    // Shaping memo stores separate entries per tracking value.
    assert!(library.shaping.len() >= 2);
}

#[test]
fn opentype_features_validate_tags_and_affect_shaping_and_cache() {
    assert_eq!(
        FontFeature::from_tag("tnum", 1),
        Some(FontFeature::TABULAR_FIGURES)
    );
    assert_eq!(FontFeature::from_tag("bad", 1), None);
    assert_eq!(FontFeature::from_tag("toolong", 1), None);
    assert_eq!(FontFeature::stylistic_set(0), None);
    assert_eq!(FontFeature::stylistic_set(21), None);
    assert_eq!(
        FontFeature::stylistic_set(1),
        Some(FontFeature::on(*b"ss01"))
    );
    assert_eq!(
        FontFeature::stylistic_set(20),
        Some(FontFeature::on(*b"ss20"))
    );

    let (library, regular, _) = library();
    let mut with_liga = options(regular);
    with_liga.features = vec![FontFeature::LIGATURES];
    let mut no_liga = options(regular);
    no_liga.features = vec![FontFeature::NO_LIGATURES];

    let a = library.layout("fi", &with_liga).unwrap();
    let b = library.layout("fi", &no_liga).unwrap();

    // `NotoSans-Regular-golden.ttf` has an `fi` ligature; disabling `liga` splits it into 2 glyphs.
    assert_eq!(a.lines()[0].glyphs.len(), 1);
    assert_eq!(b.lines()[0].glyphs.len(), 2);
    assert_eq!(
        library.shaping.len(),
        2,
        "distinct feature sets cache separately"
    );
}

#[test]
fn head_and_middle_truncation_place_ellipsis_and_keep_caret_stops_valid() {
    let (library, regular, _) = library();
    let text = "/Users/alex/projects/elegance/crates/layout.rs";

    // Single-line head truncation keeps the tail of the string with ellipsis at x = 0.
    let mut head_opts = options(regular);
    head_opts.max_width = Some(110.0);
    head_opts.line_limit = Some(1);
    head_opts.truncation_mode = TruncationMode::Head;

    let head = library.layout(text, &head_opts).unwrap();
    assert_eq!(head.lines().len(), 1);
    let head_line = &head.lines()[0];
    assert!(head_line.width <= 110.0 + 0.02, "{}", head_line.width);
    assert!(!head_line.ellipsis.is_empty());
    assert_eq!(head_line.ellipsis[0].x, 0.0);
    assert!(head_line.glyphs[0].x > 0.0);
    assert_eq!(head_line.end_byte, text.len());
    // Must end with the real suffix `.rs`.
    assert!(head_line.glyphs.last().unwrap().cluster >= text.len() - 2);
    // Caret stops start at the first visible glyph (after the ellipsis).
    assert!((head.caret_stops()[0].x - head_line.glyphs[0].x).abs() < 1e-2);

    // Single-line middle truncation keeps both start and end with ellipsis in the middle.
    let mut mid_opts = options(regular);
    mid_opts.max_width = Some(120.0);
    mid_opts.line_limit = Some(1);
    mid_opts.truncation_mode = TruncationMode::Middle;

    let mid = library.layout(text, &mid_opts).unwrap();
    assert_eq!(mid.lines().len(), 1);
    let mid_line = &mid.lines()[0];
    assert!(mid_line.width <= 120.0 + 0.02, "{}", mid_line.width);
    assert!(!mid_line.ellipsis.is_empty());
    assert!(mid_line.ellipsis[0].x > 0.0);
    assert_eq!(mid_line.glyphs[0].cluster, 0);
    assert!(mid_line.glyphs.last().unwrap().cluster >= text.len() - 2);

    // Caret stops must stay monotonic in both byte and x, with no phantom stops for elided bytes.
    let stops = mid.caret_stops();
    for pair in stops.windows(2) {
        assert!(pair[1].byte > pair[0].byte, "{pair:?}");
        assert!(pair[1].x >= pair[0].x - 1e-3, "{pair:?}");
    }
    assert!(
        stops.len() <= mid_line.glyphs.len() + 2,
        "elided middle bytes must not produce ligature sub-stops: {} stops for {} glyphs",
        stops.len(),
        mid_line.glyphs.len()
    );

    // Multi-line head and middle truncation keep exact line counts.
    let multi_text =
        "line one alpha\nline two beta\nline three gamma\nline four delta\nline five epsilon";
    let mut multi_head = options(regular);
    multi_head.max_width = Some(90.0);
    multi_head.line_limit = Some(2);
    multi_head.truncation_mode = TruncationMode::Head;
    let mh = library.layout(multi_text, &multi_head).unwrap();
    assert_eq!(mh.lines().len(), 2);
    assert!(!mh.lines()[0].ellipsis.is_empty());
    assert!(mh.lines()[1].ellipsis.is_empty());

    let mut multi_mid = options(regular);
    multi_mid.max_width = Some(90.0);
    multi_mid.line_limit = Some(3);
    multi_mid.truncation_mode = TruncationMode::Middle;
    let mm = library.layout(multi_text, &multi_mid).unwrap();
    assert_eq!(mm.lines().len(), 3);
    assert!(mm.lines()[0].ellipsis.is_empty());
    assert!(!mm.lines()[1].ellipsis.is_empty());
    assert!(mm.lines()[2].ellipsis.is_empty());
}

#[test]
fn non_finite_and_negative_typography_options_do_not_panic() {
    let (library, regular, _) = library();
    let mut opts = options(regular);
    opts.line_spacing = f32::NAN;
    opts.line_height = Some(-10.0);
    opts.line_height_multiple = Some(f32::INFINITY);
    opts.tracking = f32::NEG_INFINITY;

    let layout = library.layout("Hello\nworld", &opts).unwrap();
    assert!(layout.width().is_finite() && layout.height().is_finite());
    assert_eq!(layout.lines().len(), 2);
}
