//! Text in runs: stretches of one text that are shaped in fonts of their own, kept together on a
//! line, or stand for something else that takes room, and are laid out as one text.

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
    /// `Some(ems)`: one placeholder glyph that wide, in ems of the text's size, stands for the whole
    /// range. A width that is not finite, or is negative, is none.
    pub placeholder: Option<f32>,
    /// OpenType font features applied to this run, appended after the layout's base features.
    pub features: Vec<FontFeature>,
}

impl StyledRun {
    /// A run of `range` in `font`, with nothing else asked of it.
    pub fn new(range: Range<usize>, font: FontId) -> Self {
        Self {
            range,
            font,
            keep_together: false,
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
    pub placeholder: Option<f32>,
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
            placeholder: run.placeholder.map(sane_ems),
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

/// A width in ems that is a finite, non-negative number.
fn sane_ems(ems: f32) -> f32 {
    if ems.is_finite() { ems.max(0.0) } else { 0.0 }
}

/// What a paragraph's glyphs are made of, one entry to each glyph.
pub(crate) struct Shaped {
    pub glyphs: Vec<ShapedGlyph>,
    /// The number of the run each glyph is in; 0 for none.
    pub runs: Vec<u32>,
    pub placeholders: Vec<bool>,
    /// Where each run piece is, for the marks that break opportunities take.
    pub pieces: Vec<Piece>,
}

/// The glyphs of one run's piece of a paragraph.
pub(crate) struct Piece {
    pub glyphs: Range<usize>,
    pub keep_together: bool,
    pub placeholder: bool,
}

impl FontLibrary {
    /// Shapes the paragraph `text[start..end]`, each run in its own font and what is between them
    /// in `base`. Clusters are bytes from `start`.
    pub(crate) fn shape_paragraph(
        &self,
        text: &str,
        range: Range<usize>,
        runs: &[CleanRun],
        base: FontId,
        size: f32,
        base_features: &[FontFeature],
    ) -> Option<Shaped> {
        let mut shaped = Shaped {
            glyphs: Vec::new(),
            runs: Vec::new(),
            placeholders: Vec::new(),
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
            )?;
            self.shape_run(
                &mut shaped,
                text,
                from..to,
                range.start,
                run,
                size,
                base_features,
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
    ) -> Option<Range<usize>> {
        let first = shaped.glyphs.len();

        if piece.start < piece.end {
            let run =
                self.shape_with_fallback_and_features(font, &text[piece.clone()], size, features)?;

            for mut glyph in run.glyphs {
                glyph.cluster += piece.start - origin;
                shaped.glyphs.push(glyph);
                shaped.runs.push(number);
                shaped.placeholders.push(false);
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
    ) -> Option<()> {
        let glyphs = match run.placeholder {
            Some(ems) => {
                let first = shaped.glyphs.len();

                shaped.glyphs.push(ShapedGlyph {
                    font: run.font,
                    glyph: 0,
                    cluster: piece.start - origin,
                    advance: ems * size,
                    x_offset: 0.0,
                    y_offset: 0.0,
                });
                shaped.runs.push(run.number);
                shaped.placeholders.push(true);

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
                    )?
                } else {
                    let mut merged = Vec::with_capacity(base_features.len() + run.features.len());
                    merged.extend_from_slice(base_features);
                    merged.extend_from_slice(&run.features);

                    self.shape_piece(
                        shaped, text, piece, origin, run.font, size, run.number, &merged,
                    )?
                }
            }
        };

        shaped.pieces.push(Piece {
            glyphs,
            keep_together: run.keep_together,
            placeholder: run.placeholder.is_some(),
        });

        Some(())
    }
}

/// Applies what runs ask of the places a line may break: a placeholder is a place of its own, and
/// no break falls inside a piece that is kept together.
pub(crate) fn mark_breaks(breaks: &mut [BreakGlyph], pieces: &[Piece]) {
    for piece in pieces {
        if piece.placeholder {
            for glyph in &mut breaks[piece.glyphs.clone()] {
                glyph.tracking = 0.0;
                glyph.is_space = false;
                glyph.break_after = true;
            }
        } else if piece.keep_together && !piece.glyphs.is_empty() {
            let inside = piece.glyphs.start..piece.glyphs.end - 1;

            for glyph in &mut breaks[inside] {
                glyph.break_after = false;
            }
        }
    }
}
