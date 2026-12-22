//! Laying text out: paragraphs, wrapping, the line limit and its ellipsis, alignment, and where the
//! caret can go.
//!
//! Every distance is in points. Lines are numbered from the top; x is measured from the start of a
//! line before alignment moves it.

use crate::styled::{self, CleanRun, Shaped};
use crate::wrap::{BreakGlyph, FIT_TOLERANCE, LineRange, breaks_anywhere, trimmed_width, wrap};
use crate::{FontId, FontLibrary, ShapedGlyph, StyledRun};
use elg_geometry::{Point, Rect, Size};

/// Where the lines of a text sit within its frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlignment {
    /// Against the leading edge.
    #[default]
    Leading,
    /// Centered.
    Center,
    /// Against the trailing edge.
    Trailing,
}

impl TextAlignment {
    fn fraction(self) -> f32 {
        match self {
            Self::Leading => 0.0,
            Self::Center => 0.5,
            Self::Trailing => 1.0,
        }
    }
}

/// What to lay out text with.
#[derive(Debug, Clone, Copy)]
pub struct LayoutOptions {
    pub font: FontId,
    /// The size in points.
    pub size: f32,
    /// The width lines wrap at; `None` means no wrapping.
    pub max_width: Option<f32>,
    /// The height that bounds the number of lines; lines past it are cut with an ellipsis.
    pub max_height: Option<f32>,
    /// The most lines to show; `None` or 0 means no limit.
    pub line_limit: Option<usize>,
}

impl LayoutOptions {
    /// Options for `font` at `size` with no width, height or line limit.
    pub fn new(font: FontId, size: f32) -> Self {
        Self {
            font,
            size,
            max_width: None,
            max_height: None,
            line_limit: None,
        }
    }
}

/// A glyph placed on a line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaidGlyph {
    /// The font the glyph is in: the text's own, or a fallback.
    pub font: FontId,
    /// The glyph index in the font.
    pub glyph: u32,
    /// Byte offset in the text of the cluster it belongs to.
    pub cluster: usize,
    /// The pen position on the line.
    pub x: f32,
    /// Offset of the glyph from the pen, to the right.
    pub x_offset: f32,
    /// Offset of the glyph from the pen, upward.
    pub y_offset: f32,
    /// How far the pen moves after it.
    pub advance: f32,
    /// Whether it is a space or tab.
    pub is_space: bool,
    /// The run it is in: 0 outside every run, else one more than the place of the run in the list
    /// that [`FontLibrary::layout_runs`] was given. A run that was left out keeps its number free.
    pub run: u32,
    /// Whether it is the room of what a run stands for, and has nothing to draw.
    pub placeholder: bool,
}

/// One line of laid-out text.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The glyphs, including spaces that hang at the end of a wrapped line.
    pub glyphs: Vec<LaidGlyph>,
    /// The width without hanging spaces, with the ellipsis if there is one.
    pub width: f32,
    /// The ellipsis drawn after the glyphs, when the line limit cut the text here.
    pub ellipsis: Vec<LaidGlyph>,
    /// The byte offset where the line's text ends: the next line's text, or the end of the
    /// paragraph.
    pub end_byte: usize,
}

/// A place the caret can stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaretStop {
    /// The byte offset in the text.
    pub byte: usize,
    /// The distance from the start of the line.
    pub x: f32,
    pub line: usize,
}

/// Text laid out in a font at a size.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLayout {
    lines: Vec<Line>,
    stops: Vec<CaretStop>,
    ascent: f32,
    line_height: f32,
    text_len: usize,
}

/// Plain paragraphs that were shaped, kept so that text that is measured, placed and drawn again (as
/// it is at every width of a window being resized) is shaped once and wrapped each time.
#[derive(Default)]
pub(crate) struct ShapeMemo {
    entries: std::sync::Mutex<std::collections::HashMap<MemoKey, std::sync::Arc<KeptParagraph>>>,
    /// The ellipsis of a font at a size, which every line that is cut asks for.
    ellipses: std::sync::Mutex<std::collections::HashMap<(u64, u32, u64), Ellipsis>>,
    /// How many glyphs the paragraphs hold, which is what the size of the memo is counted in.
    glyphs: std::sync::atomic::AtomicUsize,
}

/// An ellipsis: its glyphs and their width.
type Ellipsis = std::sync::Arc<(Vec<ShapedGlyph>, f32)>;

/// Borrowed lookup trait so `ShapeMemo` cache hits perform zero `String` allocations.
trait MemoLookup {
    fn parts(&self) -> (FontId, u32, u64, &str);
}

impl PartialEq for dyn MemoLookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for dyn MemoLookup + '_ {}

impl std::hash::Hash for dyn MemoLookup + '_ {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}

/// What a paragraph's shaping depends on. A font that was registered, or whose data arrived, since
/// is a reason to shape again: they are told by the epoch, and by `forget`.
#[derive(PartialEq, Eq, Hash)]
struct MemoKey {
    font: FontId,
    size: u32,
    epoch: u64,
    text: String,
}

struct MemoKeyRef<'a> {
    font: FontId,
    size: u32,
    epoch: u64,
    text: &'a str,
}

impl MemoLookup for MemoKey {
    fn parts(&self) -> (FontId, u32, u64, &str) {
        (self.font, self.size, self.epoch, &self.text)
    }
}

impl MemoLookup for MemoKeyRef<'_> {
    fn parts(&self) -> (FontId, u32, u64, &str) {
        (self.font, self.size, self.epoch, self.text)
    }
}

impl<'a> std::borrow::Borrow<dyn MemoLookup + 'a> for MemoKey {
    fn borrow(&self) -> &(dyn MemoLookup + 'a) {
        self
    }
}

/// The shaping of a paragraph, which is the same at every width.
struct KeptParagraph {
    glyphs: Vec<ShapedGlyph>,
    breaks: Vec<BreakGlyph>,
}

/// Most glyphs the paragraphs of the memo hold, about 40 bytes each with their breaks: 40 MB. A window of
/// text-heavy views has some tens of thousands, and a memo that is too small for what is drawn is worse
/// than none, since it shapes again what it just dropped in every frame.
const MEMO_GLYPHS: usize = 1_000_000;

/// Cap on total cached paragraphs so empty/zero-glyph paragraphs cannot grow the map unboundedly.
const MAX_MEMO_ENTRIES: usize = 16_384;

impl ShapeMemo {
    /// How many paragraphs are kept.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.lock().map_or(0, |entries| entries.len())
    }

    /// Drops everything: the fonts that shape text changed.
    pub(crate) fn forget(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }

        self.glyphs.store(0, std::sync::atomic::Ordering::Relaxed);

        if let Ok(mut ellipses) = self.ellipses.lock() {
            ellipses.clear();
        }
    }
}

/// Storage for a paragraph's shaped glyphs: shared `Arc<KeptParagraph>` on `ShapeMemo` hits (zero
/// cloning of glyphs/breaks/runs/placeholders), or owned vectors for styled/uncached paragraphs.
enum ParagraphData {
    Kept(std::sync::Arc<KeptParagraph>),
    Owned {
        glyphs: Vec<ShapedGlyph>,
        runs: Vec<u32>,
        placeholders: Vec<bool>,
        breaks: Vec<BreakGlyph>,
    },
}

impl ParagraphData {
    fn glyphs(&self) -> &[ShapedGlyph] {
        match self {
            Self::Kept(kept) => &kept.glyphs,
            Self::Owned { glyphs, .. } => glyphs,
        }
    }

    fn breaks(&self) -> &[BreakGlyph] {
        match self {
            Self::Kept(kept) => &kept.breaks,
            Self::Owned { breaks, .. } => breaks,
        }
    }

    fn run_at(&self, index: usize) -> u32 {
        match self {
            Self::Kept(_) => 0,
            Self::Owned { runs, .. } => runs[index],
        }
    }

    fn placeholder_at(&self, index: usize) -> bool {
        match self {
            Self::Kept(_) => false,
            Self::Owned { placeholders, .. } => placeholders[index],
        }
    }
}

/// A paragraph, shaped and broken into lines, before the line limit is applied.
struct Paragraph {
    /// Byte offset of the paragraph in the text.
    start: usize,
    /// Byte offset one past its text, at the line break or the end.
    end: usize,
    data: ParagraphData,
    lines: Vec<LineRange>,
}

impl Paragraph {
    fn breaks(&self) -> &[BreakGlyph] {
        self.data.breaks()
    }

    /// The byte where a line ending before glyph `end` stops.
    fn byte_before(&self, end: usize) -> usize {
        match self.data.glyphs().get(end) {
            Some(glyph) => self.start + glyph.cluster,
            None => self.end,
        }
    }

    /// The glyphs `begin..end` placed along a line.
    fn place(&self, begin: usize, end: usize) -> Vec<LaidGlyph> {
        let glyphs = self.data.glyphs();
        let breaks = self.data.breaks();
        let mut x = 0.0;
        let mut placed = Vec::with_capacity(end.saturating_sub(begin));

        for index in begin..end {
            let glyph = &glyphs[index];

            placed.push(LaidGlyph {
                font: glyph.font,
                glyph: glyph.glyph,
                cluster: self.start + glyph.cluster,
                x,
                x_offset: glyph.x_offset,
                y_offset: glyph.y_offset,
                advance: glyph.advance,
                is_space: breaks[index].is_space,
                run: self.data.run_at(index),
                placeholder: self.data.placeholder_at(index),
            });

            x += glyph.advance;
        }

        placed
    }
}

/// What a line may do after each glyph, from the character that glyph stands for.
fn break_glyphs(text: &str, glyphs: &[ShapedGlyph]) -> Vec<BreakGlyph> {
    let mut breaks = Vec::new();

    for glyph in glyphs {
        let character = text
            .get(glyph.cluster..)
            .and_then(|rest| rest.chars().next());

        let is_space = matches!(character, Some(' ' | '\t'));
        let is_hyphen = character == Some('-');
        let is_cjk = character.is_some_and(breaks_anywhere);

        breaks.push(BreakGlyph {
            advance: glyph.advance,
            is_space,
            break_after: is_space || is_hyphen || is_cjk,
        });
    }

    breaks
}

impl FontLibrary {
    /// Lays out `text`. Returns `None` for an unknown font.
    ///
    /// Paragraphs end at line breaks; each wraps at the maximum width. When there are more lines
    /// than the line limit or the height allows, the extra lines are dropped and the last one is
    /// shortened to make room for an ellipsis.
    pub fn layout(&self, text: &str, options: &LayoutOptions) -> Option<TextLayout> {
        self.layout_runs(text, &[], options)
    }

    /// Like [`layout`](Self::layout), but does not read from or insert into the shared shaping
    /// memo. Use for transient text (such as frame-time readouts) whose strings change every
    /// refresh and would otherwise accumulate in the memo.
    pub fn layout_uncached(&self, text: &str, options: &LayoutOptions) -> Option<TextLayout> {
        self.layout_runs_with(text, &[], options, false)
    }

    /// [`layout`](Self::layout) with stretches of the text in fonts of their own: the text outside
    /// every run is in `options.font`. The lines are as high as the tallest font in use, as the
    /// fonts that stand in for missing glyphs are not counted. Runs that are not inside the text, or
    /// overlap, are left out; the glyphs say which run they are in.
    pub fn layout_runs(
        &self,
        text: &str,
        runs: &[StyledRun],
        options: &LayoutOptions,
    ) -> Option<TextLayout> {
        self.layout_runs_with(text, runs, options, true)
    }

    fn layout_runs_with(
        &self,
        text: &str,
        runs: &[StyledRun],
        options: &LayoutOptions,
        cache: bool,
    ) -> Option<TextLayout> {
        elg_core::elg_zone!("text layout");

        let metrics = self.metrics(options.font)?;
        let size = sane_size(options.size);
        let runs = self.usable(styled::clean(text, runs), options.font);
        let mut ascent = metrics.ascent;
        let mut line_height = metrics.line_height(size);

        for run in &runs {
            if let Some(own) = self.metrics(run.font) {
                ascent = ascent.max(own.ascent);
                line_height = line_height.max(own.line_height(size));
            }
        }

        let max_width = match options.max_width {
            Some(width) if !width.is_nan() => width.max(0.0),
            _ => f32::INFINITY,
        };

        let paragraphs = self.paragraphs(
            text,
            &runs,
            ShapeParams {
                font: options.font,
                size,
                cache,
            },
            max_width,
        )?;
        let max_lines = allowed_lines(options, line_height);

        let mut lines = keep_lines(&paragraphs, max_lines);
        let total: usize = paragraphs.iter().map(|p| p.lines.len()).sum();

        if total > max_lines {
            let (ellipsis, ellipsis_width) = self.ellipsis(options.font, size);

            cut_last_line(
                &mut lines,
                &paragraphs,
                max_lines,
                &ellipsis,
                ellipsis_width,
                max_width,
            );
        }

        let stops = caret_stops(&lines, text);

        Some(TextLayout {
            lines,
            stops,
            ascent: ascent * size,
            line_height,
            text_len: text.len(),
        })
    }

    /// The runs whose fonts exist; the others are shaped in the text's own font.
    fn usable(&self, mut runs: Vec<CleanRun>, base: FontId) -> Vec<CleanRun> {
        for run in &mut runs {
            if self.metrics(run.font).is_none() {
                run.font = base;
            }
        }

        runs
    }

    /// The glyphs, the run and placeholder mark of each, and the break opportunities of the paragraph
    /// `body`, which begins at byte `start` of `text`. Plain text (no runs) is shaped once.
    fn shaped_paragraph(
        &self,
        text: &str,
        body: &str,
        start: usize,
        runs: &[CleanRun],
        params: ShapeParams,
    ) -> Option<ParagraphData> {
        let ShapeParams { font, size, cache } = params;
        let size_bits = size.to_bits();
        let epoch = self.epoch();
        if cache && runs.is_empty() {
            let lookup = MemoKeyRef {
                font,
                size: size_bits,
                epoch,
                text: body,
            };
            if let Ok(entries) = self.shaping.entries.lock()
                && let Some(kept) = entries.get(&lookup as &dyn MemoLookup)
            {
                return Some(ParagraphData::Kept(std::sync::Arc::clone(kept)));
            }
        }

        elg_core::elg_zone!("text shaping (not kept)");

        let Shaped {
            glyphs,
            runs: glyph_runs,
            placeholders,
            pieces,
        } = self.shape_paragraph(text, start..start + body.len(), runs, font, size)?;
        let mut breaks = break_glyphs(body, &glyphs);

        styled::mark_breaks(&mut breaks, &pieces);

        if cache
            && runs.is_empty()
            && glyph_runs.iter().all(|run| *run == 0)
            && placeholders.iter().all(|placeholder| !placeholder)
        {
            let kept = std::sync::Arc::new(KeptParagraph { glyphs, breaks });
            let weight = kept.glyphs.len().max(1);

            if let Ok(mut entries) = self.shaping.entries.lock() {
                let held = self
                    .shaping
                    .glyphs
                    .fetch_add(weight, std::sync::atomic::Ordering::Relaxed)
                    + weight;

                if held > MEMO_GLYPHS || entries.len() >= MAX_MEMO_ENTRIES {
                    // Drop half of entries; if remaining glyphs still exceed budget, clear so
                    // subsequent inserts do not re-trigger O(N) retain on every call.
                    let mut count = 0;
                    let half = entries.len() / 2;

                    entries.retain(|_, _| {
                        count += 1;

                        count <= half
                    });

                    let mut left: usize = entries
                        .values()
                        .map(|entry| entry.glyphs.len().max(1))
                        .sum();
                    if left + weight > MEMO_GLYPHS {
                        entries.clear();
                        left = 0;
                    }

                    self.shaping
                        .glyphs
                        .store(left + weight, std::sync::atomic::Ordering::Relaxed);
                }

                let key = MemoKey {
                    font,
                    size: size_bits,
                    epoch,
                    text: body.to_owned(),
                };
                entries.insert(key, std::sync::Arc::clone(&kept));
            }

            return Some(ParagraphData::Kept(kept));
        }

        Some(ParagraphData::Owned {
            glyphs,
            runs: glyph_runs,
            placeholders,
            breaks,
        })
    }

    /// Splits `text` at line breaks, shapes each paragraph and breaks it into lines.
    fn paragraphs(
        &self,
        text: &str,
        runs: &[CleanRun],
        params: ShapeParams,
        max_width: f32,
    ) -> Option<Vec<Paragraph>> {
        let mut paragraphs = Vec::new();
        let mut start = 0;

        for piece in text.split('\n') {
            let after_piece = start + piece.len();
            let body = piece.strip_suffix('\r').unwrap_or(piece);

            let data = self.shaped_paragraph(text, body, start, runs, params)?;
            let lines = wrap(data.breaks(), max_width);

            paragraphs.push(Paragraph {
                start,
                // Before a carriage return: that is where the line's text ends.
                end: start + body.len(),
                data,
                lines,
            });

            start = after_piece + 1;
        }

        Some(paragraphs)
    }

    /// The ellipsis in `font`: "…", or three periods when the font has no glyph for it.
    fn ellipsis(&self, font: FontId, size: f32) -> (Vec<ShapedGlyph>, f32) {
        // Shaping it builds the font's shaping tables, which a text cut at the end of a line did for every
        // layout of it: it is kept for the font and the size, until what shapes changes.
        let key = (font.0, size.to_bits(), self.epoch());

        if let Ok(kept) = self.shaping.ellipses.lock()
            && let Some(found) = kept.get(&key)
        {
            return (found.0.clone(), found.1);
        }

        let made = self.shape_ellipsis(font, size);

        if let Ok(mut kept) = self.shaping.ellipses.lock() {
            if kept.len() >= 256 {
                kept.clear();
            }

            kept.insert(key, std::sync::Arc::new(made.clone()));
        }

        made
    }

    fn shape_ellipsis(&self, font: FontId, size: f32) -> (Vec<ShapedGlyph>, f32) {
        let drawable = |text: &str| {
            let run = self.shape(font, text, size)?;

            let all_present = !run.glyphs.is_empty() && run.glyphs.iter().all(|g| g.glyph != 0);

            all_present.then_some(run.glyphs)
        };

        let glyphs = drawable("\u{2026}")
            .or_else(|| drawable("..."))
            .unwrap_or_default();

        let width = glyphs.iter().map(|g| g.advance).sum();

        (glyphs, width)
    }
}

/// A size that is a finite, non-negative, bounded number of points.
fn sane_size(size: f32) -> f32 {
    crate::font::sane_size(size)
}

/// How many lines may show: the line limit, and as many as the height has room for (at least one).
fn allowed_lines(options: &LayoutOptions, line_height: f32) -> usize {
    let mut allowed = options
        .line_limit
        .filter(|&limit| limit > 0)
        .unwrap_or(usize::MAX);

    let height = options.max_height.filter(|h| h.is_finite());

    if let Some(height) = height
        && line_height > 0.0
    {
        let fitting = ((height + 0.01) / line_height).floor().max(1.0);

        allowed = allowed.min(fitting as usize);
    }

    allowed
}

/// The first `max_lines` lines of the paragraphs, as they wrapped.
fn keep_lines(paragraphs: &[Paragraph], max_lines: usize) -> Vec<Line> {
    let mut lines = Vec::new();

    for paragraph in paragraphs {
        for range in &paragraph.lines {
            if lines.len() == max_lines {
                return lines;
            }

            lines.push(Line {
                glyphs: paragraph.place(range.begin, range.end),
                width: range.width,
                ellipsis: Vec::new(),
                end_byte: paragraph.byte_before(range.end),
            });
        }
    }

    lines
}

/// Shortens the last kept line so an ellipsis fits after it, and draws the ellipsis there.
fn cut_last_line(
    lines: &mut [Line],
    paragraphs: &[Paragraph],
    max_lines: usize,
    ellipsis: &[ShapedGlyph],
    ellipsis_width: f32,
    max_width: f32,
) {
    let Some((paragraph, range)) = nth_line(paragraphs, max_lines - 1) else {
        return;
    };

    let breaks = paragraph.breaks();
    let glyphs = paragraph.data.glyphs();

    let drop_trailing_spaces = |end: &mut usize, visible: &mut f32| {
        while *end > range.begin && breaks[*end - 1].is_space {
            *end -= 1;
            *visible = (*visible - breaks[*end].advance).max(0.0);
        }
    };

    let mut end = range.end;
    let mut visible: f32 = breaks[range.begin..end].iter().map(|g| g.advance).sum();
    drop_trailing_spaces(&mut end, &mut visible);

    // Take glyphs off until the text and the ellipsis fit the width.
    loop {
        let fits = visible + ellipsis_width <= max_width + FIT_TOLERANCE;

        if fits || end == range.begin {
            break;
        }

        end -= 1;
        visible = (visible - breaks[end].advance).max(0.0);

        // Never between the glyphs of one cluster: a base without its mark is wrong text.
        while end > range.begin && glyphs[end].cluster == glyphs[end - 1].cluster {
            end -= 1;
            visible = (visible - breaks[end].advance).max(0.0);
        }

        drop_trailing_spaces(&mut end, &mut visible);
    }

    let visible = trimmed_width(breaks, range.begin, end);
    let end_byte = paragraph.byte_before(end);

    let Some(line) = lines.last_mut() else {
        return;
    };

    line.glyphs = paragraph.place(range.begin, end);
    line.width = visible + ellipsis_width;
    line.end_byte = end_byte;
    line.ellipsis = place_ellipsis(ellipsis, visible, end_byte);
}

/// The paragraph and line range of the `index`th line of all the paragraphs.
fn nth_line(paragraphs: &[Paragraph], index: usize) -> Option<(&Paragraph, LineRange)> {
    let mut remaining = index;

    for paragraph in paragraphs {
        if remaining < paragraph.lines.len() {
            return Some((paragraph, paragraph.lines[remaining]));
        }

        remaining -= paragraph.lines.len();
    }

    None
}

/// The ellipsis glyphs laid after `start_x`, standing for the text from `end_byte` on.
fn place_ellipsis(ellipsis: &[ShapedGlyph], start_x: f32, end_byte: usize) -> Vec<LaidGlyph> {
    let mut x = start_x;
    let mut placed = Vec::new();

    for glyph in ellipsis {
        placed.push(LaidGlyph {
            font: glyph.font,
            glyph: glyph.glyph,
            cluster: end_byte,
            x,
            x_offset: glyph.x_offset,
            y_offset: glyph.y_offset,
            advance: glyph.advance,
            is_space: false,
            run: 0,
            placeholder: false,
        });

        x += glyph.advance;
    }

    placed
}

/// Characters that extend the preceding grapheme cluster (combining marks, joiners, variation
/// selectors, emoji skin tone modifiers) and should not receive internal ligature caret stops.
fn is_extending_cluster_char(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F
            | 0x0591..=0x05BD
            | 0x05BF
            | 0x05C1..=0x05C2
            | 0x05C4..=0x05C5
            | 0x05C7
            | 0x064B..=0x065F
            | 0x0670
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200C..=0x200D
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xE0100..=0xE01EF
            | 0x1F3FB..=0x1F3FF
    )
}

/// Byte offsets of distinct base characters inside `text[start..end]`, used to subdivide
/// multi-character OpenType ligatures (like `"fi"`) into proportional caret stops while keeping
/// combining marks and ZWJ sequences attached to their base.
fn cluster_sub_stops(text: &str, start: usize, end: usize) -> Vec<usize> {
    let Some(slice) = text.get(start..end) else {
        return vec![start];
    };

    let mut offsets = Vec::new();
    let mut after_zwj = false;

    for (rel, c) in slice.char_indices() {
        if rel == 0 {
            offsets.push(start);
        } else if !after_zwj && !is_extending_cluster_char(c) {
            offsets.push(start + rel);
        }
        after_zwj = c == '\u{200D}';
    }

    if offsets.is_empty() {
        offsets.push(start);
    }

    offsets
}

/// One stop per cluster start (subdividing multi-character ligatures proportionally), and one at
/// the end of every line, ordered by logical byte offset within each line (handling both LTR
/// ascending and RTL descending glyph clusters).
fn caret_stops(lines: &[Line], text: &str) -> Vec<CaretStop> {
    let text_len = text.len();
    let mut stops = Vec::new();

    for (index, line) in lines.iter().enumerate() {
        let descending = match (line.glyphs.first(), line.glyphs.last()) {
            (Some(first), Some(last)) => first.cluster > last.cluster,
            _ => false,
        };

        let line_start = stops.len();
        let line_end = line.end_byte.min(text_len);
        let mut x = 0.0;

        if descending {
            // In an RTL visual line, logical end is at x = 0 (left edge) and each cluster's logical
            // start sits at the right edge of its glyphs.
            stops.push(CaretStop {
                byte: line_end,
                x: 0.0,
                line: index,
            });

            let mut i = 0;
            let mut next_byte = line_end;
            while i < line.glyphs.len() {
                let cluster = line.glyphs[i].cluster;
                let x_left = x;
                while i < line.glyphs.len() && line.glyphs[i].cluster == cluster {
                    x += line.glyphs[i].advance;
                    i += 1;
                }
                let advance = x - x_left;
                let sub = if next_byte > cluster {
                    cluster_sub_stops(text, cluster, next_byte)
                } else {
                    vec![cluster]
                };
                let count = sub.len() as f32;
                for (part, byte) in sub.into_iter().enumerate() {
                    stops.push(CaretStop {
                        byte,
                        x: x - advance * (part as f32 / count),
                        line: index,
                    });
                }
                next_byte = cluster;
            }

            // Sort this line's stops into ascending logical byte order so `caret_stops`, `snapped`,
            // and `selection_rects` always see monotonic bytes.
            stops[line_start..].sort_by_key(|stop| stop.byte);
            let mut write = line_start;
            for read in line_start..stops.len() {
                if write > line_start && stops[write - 1].byte == stops[read].byte {
                    stops[write - 1] = stops[read];
                } else {
                    stops[write] = stops[read];
                    write += 1;
                }
            }
            stops.truncate(write);
        } else {
            let mut i = 0;
            while i < line.glyphs.len() {
                let cluster = line.glyphs[i].cluster;
                let x_start = x;
                while i < line.glyphs.len() && line.glyphs[i].cluster == cluster {
                    x += line.glyphs[i].advance;
                    i += 1;
                }
                let next_cluster = line
                    .glyphs
                    .get(i)
                    .map_or(line_end, |g| g.cluster.min(line_end));
                let advance = x - x_start;
                let sub = if next_cluster > cluster {
                    cluster_sub_stops(text, cluster, next_cluster)
                } else {
                    vec![cluster]
                };
                let count = sub.len() as f32;
                for (part, byte) in sub.into_iter().enumerate() {
                    stops.push(CaretStop {
                        byte,
                        x: x_start + advance * (part as f32 / count),
                        line: index,
                    });
                }
            }

            let end = CaretStop {
                byte: line_end,
                x,
                line: index,
            };

            let repeats_last = stops
                .last()
                .is_some_and(|last| last.line == index && last.byte == end.byte);

            if !repeats_last {
                stops.push(end);
            }
        }
    }

    if stops.is_empty() {
        stops.push(CaretStop {
            byte: 0,
            x: 0.0,
            line: 0,
        });
    }

    stops
}

impl TextLayout {
    /// The lines, top to bottom. There is always at least one.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The distance from the top of a line to its baseline.
    pub fn ascent(&self) -> f32 {
        self.ascent
    }

    /// The distance between two baselines.
    pub fn line_height(&self) -> f32 {
        self.line_height
    }

    /// The caret stops, in text order.
    pub fn caret_stops(&self) -> &[CaretStop] {
        &self.stops
    }

    /// The width of the widest line.
    pub fn width(&self) -> f32 {
        self.lines.iter().map(|line| line.width).fold(0.0, f32::max)
    }

    /// The height of all lines.
    pub fn height(&self) -> f32 {
        self.lines.len() as f32 * self.line_height
    }

    /// The size the text takes.
    pub fn size(&self) -> Size {
        Size::new(self.width(), self.height())
    }

    /// The length of the text this layout is of.
    pub fn text_len(&self) -> usize {
        self.text_len
    }

    /// How far line `index` is moved right by `alignment` in a frame `frame_width` wide.
    pub fn line_offset(&self, index: usize, frame_width: f32, alignment: TextAlignment) -> f32 {
        let width = self.lines.get(index).map_or(0.0, |line| line.width);

        (frame_width - width) * alignment.fraction()
    }

    /// The baseline of line `index` for a frame whose top is at `frame_y`, snapped to whole device
    /// pixels at `scale` pixels per point.
    pub fn baseline(&self, index: usize, frame_y: f32, scale: f32) -> f32 {
        let y = frame_y + self.ascent + index as f32 * self.line_height;

        if scale > 0.0 && scale.is_finite() {
            (y * scale).round() / scale
        } else {
            y
        }
    }

    /// The glyph under `point`, given relative to the frame's top-left. Unlike
    /// [`offset_at`](Self::offset_at) it never clamps: a point below the text, or beside the line,
    /// or not a number, is on no glyph.
    pub fn glyph_at(
        &self,
        point: Point,
        frame_width: f32,
        alignment: TextAlignment,
    ) -> Option<&LaidGlyph> {
        let inside = point.x.is_finite() && point.y.is_finite() && point.y >= 0.0;

        if !inside || self.line_height <= 0.0 {
            return None;
        }

        let index = (point.y / self.line_height).floor() as usize;
        let line = self.lines.get(index)?;
        let x = point.x - self.line_offset(index, frame_width, alignment);

        line.glyphs
            .iter()
            .find(|glyph| x >= glyph.x && x < glyph.x + glyph.advance)
    }

    /// The byte offset of the caret stop nearest `point`, given relative to the frame's top-left.
    ///
    /// The line comes from the height alone, clamped to the first and last line; on it the stop
    /// nearest in x wins, the earlier on a tie.
    pub fn offset_at(&self, point: Point, frame_width: f32, alignment: TextAlignment) -> usize {
        if point.x.is_nan() {
            return 0;
        }

        let line = self.line_at(point.y);
        let on_line = self.stops.iter().filter(|stop| stop.line == line);

        if point.x.is_infinite() {
            let extreme = if point.x.is_sign_negative() {
                on_line.min_by(|a, b| a.x.total_cmp(&b.x))
            } else {
                on_line.max_by(|a, b| a.x.total_cmp(&b.x))
            };
            return extreme.map_or(0, |stop| stop.byte);
        }

        let x = point.x - self.line_offset(line, frame_width, alignment);

        let mut nearest: Option<(usize, f32)> = None;

        for stop in on_line {
            let distance = (stop.x - x).abs();

            let closer = nearest.is_none_or(|(_, best)| distance < best);

            if closer {
                nearest = Some((stop.byte, distance));
            }
        }

        nearest.map_or(0, |(byte, _)| byte)
    }

    /// The line a height `y` below the frame's top falls on, clamped to the lines there are.
    fn line_at(&self, y: f32) -> usize {
        let height = if self.line_height > 0.0 {
            self.line_height
        } else {
            1.0
        };
        let last = self.lines.len().saturating_sub(1);

        if y.is_nan() {
            return 0;
        }

        let line = (y / height).floor().max(0.0) as usize;

        line.min(last)
    }

    /// The nearest caret stop's byte at or after `byte` (when `up`), else at or before it. Bytes
    /// past the last stop clamp to the last stop, so text cut off by a line limit cannot be reached.
    pub fn snapped(&self, byte: usize, up: bool) -> usize {
        let stop = if up {
            self.stops
                .iter()
                .find(|stop| stop.byte >= byte)
                .or(self.stops.last())
        } else {
            self.stops
                .iter()
                .rev()
                .find(|stop| stop.byte <= byte)
                .or(self.stops.first())
        };

        stop.map_or(0, |stop| stop.byte)
    }

    /// One rectangle per line for the selection `start..end` (bytes), relative to the frame's
    /// top-left. A selection that takes in a line break extends its line's rectangle a little.
    pub fn selection_rects(
        &self,
        start: usize,
        end: usize,
        text: &str,
        frame_width: f32,
        alignment: TextAlignment,
        size: f32,
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        let mut stop_cursor = 0;

        for index in 0..self.lines.len() {
            while stop_cursor < self.stops.len() && self.stops[stop_cursor].line < index {
                stop_cursor += 1;
            }
            let line_start = stop_cursor;
            while stop_cursor < self.stops.len() && self.stops[stop_cursor].line == index {
                stop_cursor += 1;
            }
            let on_line = &self.stops[line_start..stop_cursor];

            let (Some(first), Some(last)) = (on_line.first(), on_line.last()) else {
                continue;
            };

            let from = start.max(first.byte);
            let to = end.min(last.byte);

            let bytes = text.as_bytes();
            let at_line_feed = bytes.get(last.byte) == Some(&b'\n');
            let at_crlf =
                bytes.get(last.byte) == Some(&b'\r') && bytes.get(last.byte + 1) == Some(&b'\n');
            let ends_at_break = at_line_feed || at_crlf;
            let takes_break = ends_at_break && start <= last.byte && end > last.byte;

            if from >= to && !takes_break {
                continue;
            }

            // The x of the last stop at or before a byte.
            let x_at = |byte: usize| {
                on_line
                    .iter()
                    .rev()
                    .find(|stop| stop.byte <= byte)
                    .map_or(first.x, |stop| stop.x)
            };

            let (x0, x1) = if from < to {
                (x_at(from), x_at(to))
            } else {
                (last.x, last.x)
            };
            let left = x0.min(x1);
            let mut right = x0.max(x1);

            if takes_break {
                right += sane_size(size) * 0.3;
            }

            let offset = self.line_offset(index, frame_width, alignment);

            rects.push(Rect::new(
                offset + left,
                index as f32 * self.line_height,
                right - left,
                self.line_height,
            ));
        }

        rects
    }
}

/// Parameters for shaping a paragraph inside [`FontLibrary::paragraphs`].
#[derive(Clone, Copy)]
struct ShapeParams {
    font: FontId,
    size: f32,
    cache: bool,
}

#[cfg(test)]
mod uncached_tests {
    use super::*;

    #[test]
    fn layout_uncached_shapes_text_without_growing_the_shaping_memo() {
        let (library, font, _) = crate::tests::library();
        let options = LayoutOptions::new(font, 14.0);

        let uncached = library
            .layout_uncached("fps 75.0 · mem 340 MB", &options)
            .expect("uncached layout");
        assert!(!uncached.lines.is_empty());
        assert_eq!(library.shaping.entries.lock().unwrap().len(), 0);

        let cached = library
            .layout("fps 75.0 · mem 340 MB", &options)
            .expect("cached layout");
        assert_eq!(uncached.width(), cached.width());
        assert_eq!(library.shaping.entries.lock().unwrap().len(), 1);
    }
}
