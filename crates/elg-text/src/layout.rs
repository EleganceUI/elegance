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

/// What a paragraph's shaping depends on. A font that was registered, or whose data arrived, since
/// is a reason to shape again: they are told by the epoch, and by `forget`.
#[derive(PartialEq, Eq, Hash)]
struct MemoKey {
    font: FontId,
    size: u32,
    epoch: u64,
    text: String,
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

/// A paragraph, shaped and broken into lines, before the line limit is applied.
struct Paragraph {
    /// Byte offset of the paragraph in the text.
    start: usize,
    /// Byte offset one past its text, at the line break or the end.
    end: usize,
    glyphs: Vec<ShapedGlyph>,
    /// The run of each glyph, and whether it is a placeholder.
    runs: Vec<u32>,
    placeholders: Vec<bool>,
    breaks: Vec<BreakGlyph>,
    lines: Vec<LineRange>,
}

impl Paragraph {
    /// The byte where a line ending before glyph `end` stops.
    fn byte_before(&self, end: usize) -> usize {
        match self.glyphs.get(end) {
            Some(glyph) => self.start + glyph.cluster,
            None => self.end,
        }
    }

    /// The glyphs `begin..end` placed along a line.
    fn place(&self, begin: usize, end: usize) -> Vec<LaidGlyph> {
        let mut x = 0.0;
        let mut placed = Vec::new();

        for index in begin..end {
            let glyph = &self.glyphs[index];

            placed.push(LaidGlyph {
                font: glyph.font,
                glyph: glyph.glyph,
                cluster: self.start + glyph.cluster,
                x,
                x_offset: glyph.x_offset,
                y_offset: glyph.y_offset,
                advance: glyph.advance,
                is_space: self.breaks[index].is_space,
                run: self.runs[index],
                placeholder: self.placeholders[index],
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

        let paragraphs = self.paragraphs(text, &runs, options.font, size, max_width)?;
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

        let stops = caret_stops(&lines, text.len());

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
    #[allow(clippy::type_complexity)]
    fn shaped_paragraph(
        &self,
        text: &str,
        body: &str,
        start: usize,
        runs: &[CleanRun],
        font: FontId,
        size: f32,
    ) -> Option<(Vec<ShapedGlyph>, Vec<u32>, Vec<bool>, Vec<BreakGlyph>)> {
        let key = runs.is_empty().then(|| MemoKey {
            font,
            size: size.to_bits(),
            epoch: self.epoch(),
            text: body.to_owned(),
        });

        if let Some(key) = &key
            && let Ok(entries) = self.shaping.entries.lock()
            && let Some(kept) = entries.get(key)
        {
            let glyphs = kept.glyphs.clone();
            let count = glyphs.len();

            return Some((
                glyphs,
                vec![0; count],
                vec![false; count],
                kept.breaks.clone(),
            ));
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

        if let Some(key) = key
            && glyph_runs.iter().all(|run| *run == 0)
            && placeholders.iter().all(|placeholder| !placeholder)
            && let Ok(mut entries) = self.shaping.entries.lock()
        {
            let held = self
                .shaping
                .glyphs
                .fetch_add(glyphs.len(), std::sync::atomic::Ordering::Relaxed)
                + glyphs.len();

            if held > MEMO_GLYPHS {
                // Half of them go, so that text that is laid out again is not all shaped again at once.
                let mut kept = 0;
                let half = entries.len() / 2;

                entries.retain(|_, _| {
                    kept += 1;

                    kept <= half
                });

                let left: usize = entries.values().map(|kept| kept.glyphs.len()).sum();

                self.shaping
                    .glyphs
                    .store(left + glyphs.len(), std::sync::atomic::Ordering::Relaxed);
            }

            entries.insert(
                key,
                std::sync::Arc::new(KeptParagraph {
                    glyphs: glyphs.clone(),
                    breaks: breaks.clone(),
                }),
            );
        }

        Some((glyphs, glyph_runs, placeholders, breaks))
    }

    /// Splits `text` at line breaks, shapes each paragraph and breaks it into lines.
    fn paragraphs(
        &self,
        text: &str,
        runs: &[CleanRun],
        font: FontId,
        size: f32,
        max_width: f32,
    ) -> Option<Vec<Paragraph>> {
        let mut paragraphs = Vec::new();
        let mut start = 0;

        for piece in text.split('\n') {
            let after_piece = start + piece.len();
            let body = piece.strip_suffix('\r').unwrap_or(piece);

            let (glyphs, glyph_runs, placeholders, breaks) =
                self.shaped_paragraph(text, body, start, runs, font, size)?;
            let lines = wrap(&breaks, max_width);

            paragraphs.push(Paragraph {
                start,
                // Before a carriage return: that is where the line's text ends.
                end: start + body.len(),
                glyphs,
                runs: glyph_runs,
                placeholders,
                breaks,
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

/// A size that is a finite, non-negative number of points.
fn sane_size(size: f32) -> f32 {
    if size.is_finite() { size.max(0.0) } else { 0.0 }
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

    let drop_trailing_spaces = |end: &mut usize| {
        while *end > range.begin && paragraph.breaks[*end - 1].is_space {
            *end -= 1;
        }
    };

    let mut end = range.end;
    drop_trailing_spaces(&mut end);

    // Take glyphs off until the text and the ellipsis fit the width.
    loop {
        let visible = trimmed_width(&paragraph.breaks, range.begin, end);
        let fits = visible + ellipsis_width <= max_width + FIT_TOLERANCE;

        if fits || end == range.begin {
            break;
        }

        end -= 1;

        // Never between the glyphs of one cluster: a base without its mark is wrong text.
        while end > range.begin
            && paragraph.glyphs[end].cluster == paragraph.glyphs[end - 1].cluster
        {
            end -= 1;
        }

        drop_trailing_spaces(&mut end);
    }

    let visible = trimmed_width(&paragraph.breaks, range.begin, end);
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

/// One stop per cluster start, and one at the end of every line.
fn caret_stops(lines: &[Line], text_len: usize) -> Vec<CaretStop> {
    let mut stops = Vec::new();

    for (index, line) in lines.iter().enumerate() {
        let mut x = 0.0;
        let mut previous_cluster = None;

        for glyph in &line.glyphs {
            if previous_cluster != Some(glyph.cluster) {
                stops.push(CaretStop {
                    byte: glyph.cluster,
                    x,
                    line: index,
                });
            }

            previous_cluster = Some(glyph.cluster);
            x += glyph.advance;
        }

        let end = CaretStop {
            byte: line.end_byte.min(text_len),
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
        let line = self.line_at(point.y);
        let x = point.x - self.line_offset(line, frame_width, alignment);

        let mut nearest: Option<(usize, f32)> = None;

        for stop in self.stops.iter().filter(|stop| stop.line == line) {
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

        for index in 0..self.lines.len() {
            let on_line: Vec<&CaretStop> = self
                .stops
                .iter()
                .filter(|stop| stop.line == index)
                .collect();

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

            let (left, mut right) = if from < to {
                (x_at(from), x_at(to))
            } else {
                (last.x, last.x)
            };

            if takes_break {
                right += size * 0.3;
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
