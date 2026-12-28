//! Text in runs: stretches of one text that are shaped in fonts of their own, kept together on a
//! line, or stand for something else that takes room, and are laid out as one text.

use crate::bidi::{BidiClass, BidiParagraph};
use crate::wrap::BreakGlyph;
use crate::{FontFeature, FontId, FontLibrary, ShapedGlyph};
use std::ops::Range;

/// A stretch of a text shaped in a font of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct StyledRun {
    /// The bytes of the text. Clamped to the text and moved back to character boundaries; a run
    /// that ends up empty, or starts before an earlier one ends, is left out.
    pub range: Range<usize>,
    pub font: FontId,
    /// Whether no line may break inside it, as for a chip with a background.
    pub keep_together: bool,
    /// Whether the lines that its paragraph wraps to begin where it ends, as those of an item in a list do
    /// after its bullet. One that would leave them less than half of the width does nothing.
    pub hangs: bool,
    /// The size of the run in points, where it is not that of the text. A larger one makes the lines
    /// that it is on higher.
    pub size: Option<f32>,
    /// The space between the clusters of the run in points, where it is not that of the text.
    pub tracking: Option<f32>,
    /// What the whole range is the room of, instead of its text.
    pub placeholder: Option<Placeholder>,
    /// OpenType font features applied to this run, appended after the layout's base features.
    pub features: Vec<FontFeature>,
}

/// The room that something other than text takes on a line, in points. Lengths that are not finite, or
/// are negative, are none.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Placeholder {
    pub width: f32,
    /// A line that is not as high grows.
    pub height: f32,
    /// How far its baseline is from its top, which is put on the baseline of the line. None: it is in
    /// the middle of the line.
    pub baseline: Option<f32>,
}

impl Placeholder {
    /// Room that is `width` wide and leaves the line as high as it is.
    pub fn wide(width: f32) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }

    /// How far its top is above the baseline of a line whose text is `text_height` high and has the
    /// baseline `text_ascent` below its top.
    pub fn above_baseline(&self, text_ascent: f32, text_height: f32) -> f32 {
        self.baseline
            .unwrap_or(text_ascent - (text_height - self.height) / 2.0)
    }

    fn sane(self) -> Self {
        let length = |length: f32| {
            if length.is_finite() {
                length.max(0.0)
            } else {
                0.0
            }
        };

        Self {
            width: length(self.width),
            height: length(self.height),
            baseline: self.baseline.filter(|baseline| baseline.is_finite()),
        }
    }
}

impl StyledRun {
    /// A run of `range` in `font`, with nothing else asked of it.
    pub fn new(range: Range<usize>, font: FontId) -> Self {
        Self {
            range,
            font,
            keep_together: false,
            hangs: false,
            size: None,
            tracking: None,
            placeholder: None,
            features: Vec::new(),
        }
    }
}

/// A run once it is made safe to cut the text with.
#[derive(Debug, Clone)]
pub(crate) struct CleanRun {
    /// The number the glyphs of the run carry: one more than its place in the list that was given.
    pub number: u32,
    pub range: Range<usize>,
    pub font: FontId,
    pub keep_together: bool,
    pub hangs: bool,
    pub size: Option<f32>,
    pub tracking: Option<f32>,
    pub placeholder: Option<Placeholder>,
    pub features: Vec<FontFeature>,
}

/// The runs in text order, with ranges that cut at characters inside the text and no run that is
/// empty or overlaps the one before it.
pub(crate) fn clean(text: &str, runs: &[StyledRun]) -> Vec<CleanRun> {
    let inside = |byte: usize| {
        let mut byte = byte.min(text.len());

        while !text.is_char_boundary(byte) {
            byte -= 1;
        }

        byte
    };

    let mut found: Vec<CleanRun> = runs
        .iter()
        .enumerate()
        .map(|(index, run)| CleanRun {
            number: index as u32 + 1,
            range: inside(run.range.start)..inside(run.range.end),
            font: run.font,
            keep_together: run.keep_together,
            hangs: run.hangs,
            size: run.size.map(crate::font::sane_size),
            tracking: run.tracking.map(crate::layout::sane_tracking),
            placeholder: run.placeholder.map(Placeholder::sane),
            features: run.features.clone(),
        })
        .filter(|run| run.range.start < run.range.end)
        .collect();

    found.sort_by_key(|run| run.range.start);

    let mut kept: Vec<CleanRun> = Vec::new();

    for run in found {
        let overlaps = kept
            .last()
            .is_some_and(|before| run.range.start < before.range.end);

        if !overlaps {
            kept.push(run);
        }
    }

    kept
}

/// What a paragraph's glyphs are made of, one entry to each glyph.
pub(crate) struct Shaped {
    pub glyphs: Vec<ShapedGlyph>,
    /// The number of the run each glyph is in; 0 for none.
    pub runs: Vec<u32>,
    pub placeholders: Vec<bool>,
    /// The size of each glyph.
    pub sizes: Vec<f32>,
    /// Resolved UAX #9 level per glyph (empty when the paragraph is pure LTR).
    pub levels: Vec<u8>,
    /// Original UAX #9 class per glyph (empty when the paragraph is pure LTR).
    pub classes: Vec<BidiClass>,
    /// Where each run piece is, for the marks that break opportunities take.
    pub pieces: Vec<Piece>,
}

/// The glyphs of one run's piece of a paragraph.
pub(crate) struct Piece {
    pub glyphs: Range<usize>,
    pub keep_together: bool,
    pub placeholder: bool,
    pub tracking: Option<f32>,
}

impl FontLibrary {
    /// Shapes the paragraph `text[range]`, each run in its own font and each BiDi directional run
    /// with its explicit UAX #9 direction. Clusters are bytes from `range.start`, and glyphs are
    /// stored in logical cluster order for wrapping (with intra-cluster visual order preserved).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shape_paragraph(
        &self,
        text: &str,
        range: Range<usize>,
        runs: &[CleanRun],
        base: FontId,
        size: f32,
        base_features: &[FontFeature],
        bidi: &BidiParagraph,
    ) -> Option<Shaped> {
        let mut shaped = Shaped {
            glyphs: Vec::new(),
            runs: Vec::new(),
            placeholders: Vec::new(),
            sizes: Vec::new(),
            levels: Vec::new(),
            classes: Vec::new(),
            pieces: Vec::new(),
        };
        let mut cursor = range.start;

        let first = runs.partition_point(|run| run.range.end <= range.start);

        for run in &runs[first..] {
            if run.range.start >= range.end {
                break;
            }

            let from = run.range.start.max(range.start);
            let to = run.range.end.min(range.end);

            if from >= to {
                continue;
            }

            self.shape_piece(
                &mut shaped,
                text,
                cursor..from,
                range.start,
                base,
                size,
                0,
                base_features,
                bidi,
            )?;
            self.shape_run(
                &mut shaped,
                text,
                from..to,
                range.start,
                run,
                size,
                base_features,
                bidi,
            )?;
            cursor = to;
        }

        self.shape_piece(
            &mut shaped,
            text,
            cursor..range.end,
            range.start,
            base,
            size,
            0,
            base_features,
            bidi,
        )?;

        Some(shaped)
    }

    /// Text outside runs, or inside one that is not a placeholder, in `font`.
    #[allow(clippy::too_many_arguments)]
    fn shape_piece(
        &self,
        shaped: &mut Shaped,
        text: &str,
        piece: Range<usize>,
        origin: usize,
        font: FontId,
        size: f32,
        number: u32,
        features: &[FontFeature],
        bidi: &BidiParagraph,
    ) -> Option<Range<usize>> {
        let first = shaped.glyphs.len();

        if piece.start < piece.end {
            if bidi.is_pure_ltr {
                let run = self.shape_with_fallback_and_direction(
                    font,
                    &text[piece.clone()],
                    size,
                    Some(rustybuzz::Direction::LeftToRight),
                    features,
                )?;

                for mut glyph in run.glyphs {
                    glyph.cluster += piece.start - origin;
                    shaped.glyphs.push(glyph);
                    shaped.runs.push(number);
                    shaped.placeholders.push(false);
                    shaped.sizes.push(size);
                }
            } else {
                // Split this styled slice along BiDi level boundaries so every rustybuzz call
                // shapes one directional run with its exact UAX #9 direction.
                let rel_start = piece.start - origin;
                let rel_end = piece.end - origin;
                let mut seg_start = rel_start;

                while seg_start < rel_end {
                    let level = bidi.level_at_byte(seg_start);
                    let mut seg_end = seg_start;
                    let slice = &text[(origin + seg_start)..(origin + rel_end)];

                    for (offset, ch) in slice.char_indices() {
                        let at = seg_start + offset;
                        if bidi.level_at_byte(at) != level {
                            break;
                        }
                        seg_end = at + ch.len_utf8();
                    }

                    if seg_end <= seg_start {
                        break;
                    }

                    let rtl = level % 2 == 1;
                    let direction = Some(if rtl {
                        rustybuzz::Direction::RightToLeft
                    } else {
                        rustybuzz::Direction::LeftToRight
                    });
                    let mut run = self.shape_with_fallback_and_direction(
                        font,
                        &text[(origin + seg_start)..(origin + seg_end)],
                        size,
                        direction,
                        features,
                    )?;

                    // rustybuzz emits RTL glyphs in visual (descending cluster) order; convert
                    // clusters to logical order for line wrapping while keeping intra-cluster
                    // glyph order intact so line-level L2 reordering restores exact visual order.
                    if rtl {
                        reverse_clusters(&mut run.glyphs);
                    }

                    for mut glyph in run.glyphs {
                        glyph.cluster += seg_start;
                        let class = bidi.original_class_at_byte(glyph.cluster);
                        shaped.glyphs.push(glyph);
                        shaped.runs.push(number);
                        shaped.placeholders.push(false);
                        shaped.sizes.push(size);
                        shaped.levels.push(level);
                        shaped.classes.push(class);
                    }

                    seg_start = seg_end;
                }
            }
        }

        Some(first..shaped.glyphs.len())
    }

    /// A run's piece of the paragraph: its text, or the room of what it stands for.
    #[allow(clippy::too_many_arguments)]
    fn shape_run(
        &self,
        shaped: &mut Shaped,
        text: &str,
        piece: Range<usize>,
        origin: usize,
        run: &CleanRun,
        size: f32,
        base_features: &[FontFeature],
        bidi: &BidiParagraph,
    ) -> Option<()> {
        let size = run.size.unwrap_or(size);
        let glyphs = match run.placeholder {
            Some(placeholder) => {
                let first = shaped.glyphs.len();
                let rel = piece.start - origin;

                shaped.glyphs.push(ShapedGlyph {
                    font: run.font,
                    glyph: 0,
                    cluster: rel,
                    advance: placeholder.width,
                    x_offset: 0.0,
                    y_offset: 0.0,
                });
                shaped.runs.push(run.number);
                shaped.placeholders.push(true);
                shaped.sizes.push(size);
                if !bidi.is_pure_ltr {
                    shaped.levels.push(bidi.level_at_byte(rel));
                    shaped.classes.push(bidi.original_class_at_byte(rel));
                }

                first..first + 1
            }
            None => {
                if run.features.is_empty() {
                    self.shape_piece(
                        shaped,
                        text,
                        piece,
                        origin,
                        run.font,
                        size,
                        run.number,
                        base_features,
                        bidi,
                    )?
                } else {
                    let mut merged = Vec::with_capacity(base_features.len() + run.features.len());
                    merged.extend_from_slice(base_features);
                    merged.extend_from_slice(&run.features);

                    self.shape_piece(
                        shaped, text, piece, origin, run.font, size, run.number, &merged, bidi,
                    )?
                }
            }
        };

        shaped.pieces.push(Piece {
            glyphs,
            keep_together: run.keep_together,
            placeholder: run.placeholder.is_some(),
            tracking: run.tracking,
        });

        Some(())
    }
}

/// Reverses the order of clusters in `glyphs` while keeping glyphs that belong to the same cluster
/// in their existing visual order.
fn reverse_clusters(glyphs: &mut [ShapedGlyph]) {
    if glyphs.len() <= 1 {
        return;
    }

    glyphs.reverse();

    let mut start = 0;
    while start < glyphs.len() {
        let cluster = glyphs[start].cluster;
        let mut end = start + 1;

        while end < glyphs.len() && glyphs[end].cluster == cluster {
            end += 1;
        }

        if end - start > 1 {
            glyphs[start..end].reverse();
        }

        start = end;
    }
}

/// Applies what runs ask of the places a line may break: a placeholder is a place of its own, but for
/// punctuation that closes what is before it, and no break falls inside a piece that is kept together.
/// `text` is that of the paragraph.
pub(crate) fn mark_breaks(
    breaks: &mut [BreakGlyph],
    pieces: &[Piece],
    text: &str,
    glyphs: &[ShapedGlyph],
) {
    for piece in pieces {
        if piece.placeholder {
            let next = glyphs
                .get(piece.glyphs.end)
                .and_then(|glyph| text.get(glyph.cluster..))
                .and_then(|rest| rest.chars().next());
            // Where another placeholder is next, the text there is not what is shown.
            let shown = !pieces
                .iter()
                .any(|other| other.placeholder && other.glyphs.start == piece.glyphs.end);

            for glyph in &mut breaks[piece.glyphs.clone()] {
                glyph.tracking = 0.0;
                glyph.is_space = false;
                glyph.break_after = !(shown && next.is_some_and(closes));
            }
        } else if piece.keep_together && !piece.glyphs.is_empty() {
            let inside = piece.glyphs.start..piece.glyphs.end - 1;

            for glyph in &mut breaks[inside] {
                glyph.break_after = false;
            }
        }
    }
}

/// Whether `c` is punctuation that does not begin a line: it goes with what is before it.
fn closes(c: char) -> bool {
    matches!(
        c,
        '.' | ','
            | ':'
            | ';'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '%'
            | '\''
            | '"'
            | '\u{2019}'
            | '\u{201D}'
            | '\u{2026}'
            | '\u{00BB}'
            | '\u{3001}'
            | '\u{3002}'
            | '\u{FF0C}'
            | '\u{FF01}'
            | '\u{FF1F}'
    )
}
