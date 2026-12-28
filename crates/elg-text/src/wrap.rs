//! Breaking a paragraph of glyphs into lines.
//!
//! The algorithm sees only three facts per glyph, so it is tested without fonts.

/// What line breaking needs to know about a glyph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakGlyph {
    /// How far the pen moves after the glyph, in points.
    pub advance: f32,
    /// Extra tracking after this glyph when another visible glyph follows it on the same line.
    pub tracking: f32,
    /// Whether it is a space or tab. Spaces never cause a wrap: they hang past the end of a line.
    pub is_space: bool,
    /// Whether a line may break after it.
    pub break_after: bool,
}

/// One line of a paragraph: the glyphs `begin..end`, which include the spaces that hang at its end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineRange {
    /// The first glyph.
    pub begin: usize,
    /// One past the last glyph.
    pub end: usize,
    /// The width of the glyphs without the spaces at the end.
    pub width: f32,
    /// How far in the line begins, as those of a list do that are below the first one of their item.
    pub indent: f32,
}

/// How much over the width a line may run before it wraps, in points. It absorbs float error, so
/// text measured at some width also fits when laid out at that width.
pub const FIT_TOLERANCE: f32 = 0.01;

/// The width of the glyphs `begin..end` without the spaces at the end and without trailing
/// tracking after the last visible glyph.
pub fn trimmed_width(glyphs: &[BreakGlyph], begin: usize, end: usize) -> f32 {
    let mut end = end.min(glyphs.len());
    let begin = begin.min(end);
    while end > begin && glyphs[end - 1].is_space {
        end -= 1;
    }
    if begin == end {
        return 0.0;
    }
    let advances: f32 = glyphs[begin..end].iter().map(|g| g.advance).sum();
    let tracking: f32 = glyphs[begin..end - 1].iter().map(|g| g.tracking).sum();

    (advances + tracking).max(0.0)
}

/// Breaks a paragraph into lines no wider than `max_width` where possible.
///
/// A line breaks after the last opportunity that fits, or, with none, before the glyph that does
/// not fit; every line has at least one glyph. A wrapped line does not start with the spaces it
/// broke at. An empty paragraph is one empty line. Lines after the first begin `indent` further in, and
/// are as much shorter.
pub fn wrap(glyphs: &[BreakGlyph], max_width: f32, indent: f32) -> Vec<LineRange> {
    let max_width = if max_width.is_nan() {
        f32::INFINITY
    } else {
        max_width.max(0.0)
    };
    let n = glyphs.len();
    if n == 0 {
        return vec![LineRange {
            begin: 0,
            end: 0,
            width: 0.0,
            indent: 0.0,
        }];
    }
    let mut lines = Vec::new();
    let mut start = 0;
    while start < n {
        let indent = if start > 0 { indent } else { 0.0 };
        let max_width = max_width - indent;
        if start > 0 {
            while start < n && glyphs[start].is_space {
                start += 1;
            }
            if start == n {
                break;
            }
        }
        let (mut end, mut last_break, mut width) = (n, None, 0.0_f32);
        for (i, glyph) in glyphs.iter().enumerate().skip(start) {
            let prev_tracking = if i > start {
                glyphs[i - 1].tracking
            } else {
                0.0
            };
            let next_width = width + prev_tracking + glyph.advance;
            if next_width > max_width + FIT_TOLERANCE && i > start && !glyph.is_space {
                end = last_break.map_or(i, |b| b + 1);
                break;
            }
            width = next_width;
            if glyph.break_after {
                last_break = Some(i);
            }
        }
        lines.push(LineRange {
            begin: start,
            end,
            width: trimmed_width(glyphs, start, end),
            indent,
        });
        start = end;
    }
    lines
}

/// Whether a line may break after the character `c`, wherever it falls: the fullwidth and CJK
/// ranges, which have no spaces between words.
pub fn breaks_anywhere(c: char) -> bool {
    matches!(u32::from(c),
        0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x2_0000..=0x3_FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Glyphs for `text`, each `advance` wide: spaces and tabs are spaces, which a line may break
    /// after, as may a hyphen.
    fn glyphs(text: &str, advance: f32) -> Vec<BreakGlyph> {
        text.chars()
            .map(|c| {
                let is_space = c == ' ' || c == '\t';
                BreakGlyph {
                    advance,
                    tracking: 0.0,
                    is_space,
                    break_after: is_space || c == '-' || breaks_anywhere(c),
                }
            })
            .collect()
    }

    fn lines(text: &str, width: f32) -> Vec<String> {
        let g = glyphs(text, 1.0);
        let chars: Vec<char> = text.chars().collect();
        wrap(&g, width, 0.0)
            .iter()
            .map(|l| chars[l.begin..l.end].iter().collect())
            .collect()
    }

    #[test]
    fn text_that_fits_is_one_line_and_an_empty_paragraph_is_one_empty_line() {
        assert_eq!(lines("hello world", 20.0), ["hello world"]);
        assert_eq!(
            wrap(&[], 10.0, 0.0),
            [LineRange {
                begin: 0,
                end: 0,
                width: 0.0,
                indent: 0.0
            }]
        );
        assert_eq!(lines("hello world", f32::INFINITY), ["hello world"]);
        assert_eq!(lines("hello world", f32::NAN), ["hello world"]);
    }

    #[test]
    fn a_line_breaks_after_the_last_space_that_fits_and_hangs_the_space() {
        assert_eq!(lines("hello world", 8.0), ["hello ", "world"]);
        assert_eq!(
            wrap(&glyphs("hello world", 1.0), 8.0, 0.0)[0].width,
            5.0,
            "the hanging space is not part of the width"
        );
        assert_eq!(
            lines("one two three four", 9.0),
            ["one two ", "three ", "four"]
        );
    }

    #[test]
    fn spaces_never_wrap_and_wrapped_lines_start_without_them() {
        assert_eq!(lines("ab        cd", 4.0), ["ab        ", "cd"]);
        assert_eq!(lines("      ", 2.0), ["      "], "all spaces: one line");
        let g = glyphs("ab    cd", 1.0);
        let wrapped = wrap(&g, 3.0, 0.0);
        assert_eq!(
            (wrapped[1].begin, wrapped[1].end),
            (6, 8),
            "the spaces after the break belong to no line"
        );
    }

    #[test]
    fn a_hyphen_is_a_break_opportunity_and_stays_on_the_line() {
        assert_eq!(lines("well-known fact", 6.0), ["well-", "known ", "fact"]);
    }

    #[test]
    fn a_word_longer_than_the_width_breaks_inside_it() {
        assert_eq!(lines("abcdefgh", 3.0), ["abc", "def", "gh"]);
        assert_eq!(lines("ab abcdefgh", 4.0), ["ab ", "abcd", "efgh"]);
    }

    #[test]
    fn a_width_of_zero_or_less_gives_a_glyph_per_line_but_never_an_empty_line() {
        assert_eq!(lines("abc", 0.0), ["a", "b", "c"]);
        assert_eq!(lines("abc", -5.0), ["a", "b", "c"]);
    }

    #[test]
    fn cjk_text_breaks_between_any_two_characters() {
        let chars = "\u{4E2D}\u{6587}\u{6587}\u{5B57}";
        assert_eq!(lines(chars, 2.0).len(), 2);
        assert!(
            breaks_anywhere('\u{AC00}')
                && breaks_anywhere('\u{FF21}')
                && !breaks_anywhere('a')
                && !breaks_anywhere('\u{00E9}')
        );
    }

    #[test]
    fn the_tolerance_lets_text_laid_out_at_its_own_measured_width_fit() {
        let g = glyphs("abc def", 0.1);
        let total: f32 = trimmed_width(&g, 0, g.len());
        assert_eq!(wrap(&g, total, 0.0).len(), 1);
        assert_eq!(wrap(&g, total - 0.2, 0.0).len(), 2);
    }

    #[test]
    fn every_glyph_lands_in_exactly_one_line_or_is_a_skipped_space() {
        for width in [0.0, 1.0, 2.5, 5.0, 11.0] {
            let g = glyphs("the quick  brown-fox jumps", 1.0);
            let wrapped = wrap(&g, width, 0.0);
            let mut previous_end = 0;
            for line in &wrapped {
                assert!(
                    line.begin >= previous_end && line.end > line.begin,
                    "{wrapped:?}"
                );
                assert!(
                    g[previous_end..line.begin].iter().all(|x| x.is_space),
                    "only spaces are skipped between lines"
                );
                previous_end = line.end;
            }
            assert_eq!(previous_end, g.len());
        }
    }
}
