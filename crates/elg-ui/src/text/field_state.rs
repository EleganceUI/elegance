//! What a text field draws and measures with: the editor and the text shaped for it, where it is, how
//! far it is scrolled, and the caret that blinks. The element that draws it and the handler of its
//! events share it.

use crate::environment::clipboard::ClipboardHandle;
use crate::events::focus::FocusManager;
use crate::graphics::paint::DisplayList;
use crate::text::editor::{Editor, Geometry, Stop, TextSelection};
use crate::text::flow::OBJECT;
use crate::text::font::{Font, Fonts};
use crate::text::format::{Format, Formatting, Piece, Wrap, corner_of, selection_of};
use crate::text::typography::LineHeight;
use crate::tree::{ElementId, WeakTreeRef};
use crate::view::LowerContext;
use elg_core::seconds_now;
use elg_geometry::{CornerRadii, LayoutDirection, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::Binding;
use elg_render::display::{
    Clip, Command, GlyphRun, RectCommand, RunLook, TextLook, run_backgrounds, run_lines,
};
use elg_text::{
    FieldKind, FontId, LayoutOptions, LineBounds, Placeholder, StyledRun, TextAlignment,
    TextDirection, TextLayout,
};
use std::cell::RefCell;
use std::rc::Rc;

/// How long the caret is shown, and then hidden, while it blinks, in seconds.
const BLINK_HALF_PERIOD: f64 = 0.53;

/// What a shaped text was made from: the text, the font, the width, the format, the font library
/// epoch, and the layout direction.
type ShapeKey = (String, Font, Option<u32>, u64, u64, LayoutDirection);

/// The text as it is shown, and shaped for a width.
struct Shaped {
    shown: String,
    layout: TextLayout,
    /// What it was made from.
    key: ShapeKey,
}

/// A view that is in the place of a range of the text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Room {
    pub child: ElementId,
    /// The room it has on its line.
    pub room: Placeholder,
    /// What it is offered for it.
    pub offer: ProposedSize,
}

/// The sizes the tokens give.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FieldMetrics {
    pub caret_width: f32,
    pub min_width: f32,
    pub underline: f32,
    pub underline_offset: f32,
}

impl Default for FieldMetrics {
    fn default() -> Self {
        Self {
            caret_width: 1.5,
            min_width: 40.0,
            underline: 1.0,
            underline_offset: 2.0,
        }
    }
}

/// The colours a field draws in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FieldColors {
    pub text: Color,
    pub placeholder: Color,
    pub disabled_text: Color,
    pub tint: Color,
    pub selection: Color,
}

impl Default for FieldColors {
    fn default() -> Self {
        Self {
            text: Color::BLACK,
            placeholder: Color::BLACK,
            disabled_text: Color::BLACK,
            tint: Color::BLACK,
            selection: Color::BLACK,
        }
    }
}

pub(crate) struct FieldState {
    pub editor: Editor,
    pub binding: Binding<String>,
    pub selection_binding: Option<Binding<TextSelection>>,
    /// Whether `last_synced_selection` has been initialized from or written to `selection_binding`.
    pub has_synced_selection: bool,
    pub last_synced_selection: TextSelection,
    pub placeholder: String,
    pub font: Font,
    /// The height that the app gives the lines, in place of that of the font.
    line_height: Option<LineHeight>,
    /// How many lines high a text of several lines is at least.
    pub min_lines: usize,
    pub layout_direction: LayoutDirection,
    pub fonts: Option<Fonts>,
    pub colors: FieldColors,
    pub metrics: FieldMetrics,
    pub enabled: bool,
    pub clipboard: ClipboardHandle,
    pub focus: Option<FocusManager>,
    pub tree: Option<WeakTreeRef>,
    pub field_id: Option<ElementId>,
    pub editor_id: Option<ElementId>,
    /// Set when the caret moved or text changed and enclosing scroll views should reveal the caret
    /// after the next layout pass.
    pub pending_reveal: bool,
    /// Says what is different about parts of the text, if the app wants anything to be.
    formatting: Option<Rc<RefCell<Formatting>>>,
    /// What it made of the text: in text order and not overlapping, one to each run of the layout.
    pieces: Vec<Piece>,
    /// The generation of the formatting that the pieces are from.
    pieces_from: u64,
    /// The views that are in the text, as they were measured last.
    rooms: Vec<Room>,
    /// Counts the changes of the pieces and of the rooms, so that a layout made from others is made
    /// again.
    generation: u64,

    shaped: Option<Shaped>,
    /// Whether `editor`'s geometry matches the current `shaped` layout and pieces.
    geometry_fresh: bool,
    placeholder_shaped: Option<Shaped>,
    /// The width that lines wrap at, as of the last arrangement; none for a single line.
    wrap_width: Option<f32>,
    /// Where the text is, from the last arrangement.
    pub frame: Rect,
    /// The top left corner of the field that the text is in, from its last arrangement.
    pub field_corner: Point,
    pub scroll: Point,
    revealed_caret: usize,
    revealed_height: f32,
    pub focused: bool,
    blink_start: f64,
    /// Where the text is put and where the caret is across it, for the input method.
    pub input_area: Option<(Rect, f32)>,
}

impl FieldState {
    pub fn new(area: bool, binding: Binding<String>, clipboard: ClipboardHandle) -> Self {
        Self {
            editor: Editor::new(area),
            binding,
            selection_binding: None,
            has_synced_selection: false,
            last_synced_selection: TextSelection::default(),
            placeholder: String::new(),
            font: Font::default(),
            line_height: None,
            min_lines: 1,
            layout_direction: LayoutDirection::LeftToRight,
            fonts: None,
            colors: FieldColors::default(),
            metrics: FieldMetrics::default(),
            enabled: true,
            clipboard,
            focus: None,
            tree: None,
            field_id: None,
            editor_id: None,
            pending_reveal: false,
            formatting: None,
            pieces: Vec::new(),
            pieces_from: 0,
            rooms: Vec::new(),
            generation: 0,
            shaped: None,
            geometry_fresh: false,
            placeholder_shaped: None,
            wrap_width: None,
            frame: Rect::default(),
            field_corner: Point::default(),
            scroll: Point::default(),
            revealed_caret: usize::MAX,
            revealed_height: -1.0,
            focused: false,
            blink_start: 0.0,
            input_area: None,
        }
    }

    pub fn size(&self) -> f32 {
        self.font.size()
    }

    /// The caret shows right after any change.
    pub fn restart_blink(&mut self) {
        self.blink_start = seconds_now();
    }

    // --- What is shown ---

    /// What the field shows for the text: bullets for a secret, and the text of the input method at
    /// the caret.
    fn shown(&self) -> String {
        if self.editor.is_secure() {
            return self.editor.shown();
        }

        let replaced = self.replaced_text();

        if !self.editor.composing() {
            return replaced;
        }

        let at = self.replaced(self.editor.caret()).min(replaced.len());

        format!(
            "{}{}{}",
            &replaced[..at],
            self.editor.composition(),
            &replaced[at..]
        )
    }

    /// The pieces that a view is in the place of.
    fn views(&self) -> impl Iterator<Item = &Piece> {
        self.pieces.iter().filter(|piece| piece.view.is_some())
    }

    /// The text with a character for a view in the place of each range that one is in, before any
    /// composition.
    fn replaced_text(&self) -> String {
        let text = self.editor.text();
        let mut shown = String::with_capacity(text.len());
        let mut done = 0;

        for piece in self.views() {
            // The pieces are those of a text that was there before.
            if piece.range.end > text.len() || piece.range.start < done {
                continue;
            }

            shown.push_str(&text[done..piece.range.start]);
            shown.push_str(OBJECT);

            done = piece.range.end;
        }

        shown.push_str(&text[done..]);

        shown
    }

    /// Where the text at `byte` is in the text with the views in place, before any composition. A
    /// byte inside a range that a view is in the place of is at its start.
    fn replaced(&self, byte: usize) -> usize {
        let mut shift = 0_isize;

        for piece in self.views() {
            if piece.range.end <= byte {
                shift += OBJECT.len() as isize - piece.range.len() as isize;
            } else if piece.range.start < byte {
                return (piece.range.start as isize + shift) as usize;
            } else {
                break;
            }
        }

        (byte as isize + shift).max(0) as usize
    }

    /// Where the text at `byte` is in what is shown.
    fn to_shown(&self, byte: usize) -> usize {
        if self.editor.is_secure() {
            let characters = self.editor.text()[..byte].chars().count();

            return characters * crate::text::editor::BULLET.len_utf8();
        }

        let replaced = self.replaced(byte);

        if self.editor.composing() && byte > self.editor.caret() {
            replaced + self.editor.composition().len()
        } else {
            replaced
        }
    }

    // --- The format ---

    /// Has `formatting` format the text from now on.
    pub fn set_formatting(&mut self, formatting: Option<Rc<RefCell<Formatting>>>) {
        self.formatting = formatting;
        self.pieces.clear();
        self.pieces_from = 0;
        self.rooms.clear();
        self.generation += 1;
    }

    /// Has another function format the text, where one did before.
    pub fn set_format(&mut self, format: Format, wrap: Wrap, context: &LowerContext) {
        if let Some(formatting) = &self.formatting {
            formatting.borrow_mut().replace(format, wrap, context);
        }
    }

    /// Has the text formatted, if it was not as it is now. A secret is not.
    pub fn reformat(&mut self) {
        let Some(formatting) = self.formatting.clone() else {
            return;
        };
        let mut formatting = formatting.borrow_mut();

        if self.editor.is_secure() {
            formatting.clear();
        } else {
            formatting.refresh(self.editor.text());
        }

        if self.pieces_from != formatting.generation() {
            self.pieces = formatting.pieces().to_vec();
            self.pieces_from = formatting.generation();
            self.generation += 1;
        }
    }

    /// The elements of the views in the text, those that are made. Whether all of them are.
    pub fn views_shown(&self) -> (Vec<ElementId>, bool) {
        let Some(formatting) = &self.formatting else {
            return (Vec::new(), true);
        };
        let formatting = formatting.borrow();
        let shown = self
            .views()
            .filter_map(|piece| formatting.element_of(piece.view?))
            .collect();

        (shown, !formatting.is_stale())
    }

    /// Tells the tree that the text was scrolled: views in it are to be placed again.
    pub fn scrolled(&self) {
        let (Some(tree), Some(id)) = (self.tree(), self.editor_id) else {
            return;
        };

        if self.rooms.is_empty() {
            tree.invalidate_paint(id);
        } else {
            tree.invalidate_layout(id);
        }
    }

    /// Takes the room that each view in the text needs on its line.
    pub fn set_rooms(&mut self, rooms: Vec<Room>) {
        let same = self.rooms.len() == rooms.len()
            && self
                .rooms
                .iter()
                .zip(&rooms)
                .all(|(room, other)| room.child == other.child && room.room == other.room);

        if !same {
            self.generation += 1;
        }

        self.rooms = rooms;
    }

    /// The view that is in the place of `piece`, once it was measured.
    fn room_of(&self, piece: &Piece) -> Option<&Room> {
        let child = self.formatting.as_ref()?.borrow().element_of(piece.view?)?;

        self.rooms.iter().find(|room| room.child == child)
    }

    /// The views in the text with the corner that each is at in the window, from the last arrangement.
    pub fn placed_views(&self) -> Vec<(Room, Point)> {
        let Some(shaped) = &self.shaped else {
            return Vec::new();
        };

        self.pieces
            .iter()
            .enumerate()
            .filter_map(|(run, piece)| {
                let room = *self.room_of(piece)?;
                let corner = corner_of(
                    &shaped.layout,
                    run,
                    &room.room,
                    self.frame.width,
                    TextAlignment::Leading,
                )?;

                Some((
                    room,
                    Point::new(
                        self.frame.x - self.scroll.x + corner.x,
                        self.frame.y - self.scroll.y + corner.y,
                    ),
                ))
            })
            .collect()
    }

    /// The runs of the pieces in what is shown: a piece that begins at or after the text of an input
    /// method is moved by it, and one that goes past its place grows by it.
    fn runs(&self, base: FontId) -> Vec<StyledRun> {
        let Some(fonts) = &self.fonts else {
            return Vec::new();
        };
        let composing = self.editor.composing();
        let (caret, length) = (self.editor.caret(), self.editor.composition().len());

        self.pieces
            .iter()
            .map(|piece| {
                let range = &piece.range;
                let (first, last) = (self.replaced(range.start), self.replaced(range.end));
                let begin = if composing && range.start >= caret {
                    first + length
                } else {
                    first
                };
                let end = if composing && range.end > caret {
                    last + length
                } else {
                    last
                };
                let font = piece.style.font(&self.font);

                StyledRun {
                    size: (font.size() != self.size()).then_some(font.size()),
                    tracking: piece.style.tracking,
                    hangs: piece.style.hangs,
                    placeholder: piece.view.map(|_| {
                        self.room_of(piece)
                            .map_or(Placeholder::default(), |room| room.room)
                    }),
                    features: font.font_features().to_vec(),
                    ..StyledRun::new(begin..end, fonts.resolve(&font).unwrap_or(base))
                }
            })
            .collect()
    }

    /// The looks of the runs.
    fn looks(&self) -> Vec<RunLook> {
        self.pieces
            .iter()
            .map(|piece| RunLook {
                fill: piece.style.fill.clone(),
                background: piece.style.highlight,
                underline: piece.style.underline.clone().unwrap_or_default(),
                strikethrough: piece.style.strikethrough.clone().unwrap_or_default(),
            })
            .collect()
    }

    // --- Shaping ---

    /// The text shaped for `width`, made again only when what it is made from changed.
    /// Returns `(ready, rebuilt)`.
    fn shape_checked(&mut self, width: Option<f32>) -> (bool, bool) {
        self.reformat();

        let font_epoch = self.fonts.as_ref().map_or(0, |f| f.library().epoch());
        let width_bits = width.map(f32::to_bits);
        let shown = self.shown();

        if let Some(shaped) = &self.shaped
            && shaped.key.0 == shown
            && shaped.key.1 == self.font
            && shaped.key.2 == width_bits
            && shaped.key.3 == self.generation
            && shaped.key.4 == font_epoch
            && shaped.key.5 == self.layout_direction
        {
            return (true, false);
        }

        let key = (
            shown.clone(),
            self.font.clone(),
            width_bits,
            self.generation,
            font_epoch,
            self.layout_direction,
        );

        let Some(shaped) = self.shape_text(shown, width, key, true) else {
            self.shaped = None;
            self.geometry_fresh = false;

            return (false, true);
        };

        self.shaped = Some(shaped);
        self.geometry_fresh = false;

        (true, true)
    }

    /// The text shaped for `width`, made again only when what it is made from changed.
    fn shape(&mut self, width: Option<f32>) -> bool {
        self.shape_checked(width).0
    }

    fn shape_text(
        &self,
        shown: String,
        width: Option<f32>,
        key: ShapeKey,
        styled: bool,
    ) -> Option<Shaped> {
        let fonts = self.fonts.as_ref()?;
        let font = fonts.resolve(&self.font)?;
        let mut options = LayoutOptions::new(font, self.size());

        options.max_width = width;
        options.features = self.font.font_features().to_vec();

        match self.line_height {
            Some(LineHeight::Exact(height)) => options.line_height = Some(height),
            Some(LineHeight::Multiple(multiple)) => options.line_height_multiple = Some(multiple),
            None => {}
        }

        options.direction = if self.layout_direction.is_rtl() {
            TextDirection::RightToLeft
        } else {
            TextDirection::Auto
        };

        let runs = if styled { self.runs(font) } else { Vec::new() };
        let layout = fonts.library().layout_runs(&shown, &runs, &options)?;

        Some(Shaped { shown, layout, key })
    }

    fn shape_placeholder(&mut self) {
        let font_epoch = self.fonts.as_ref().map_or(0, |f| f.library().epoch());

        if let Some(shaped) = &self.placeholder_shaped
            && shaped.key.0 == self.placeholder
            && shaped.key.1 == self.font
            && shaped.key.2.is_none()
            && shaped.key.3 == 0
            && shaped.key.4 == font_epoch
            && shaped.key.5 == self.layout_direction
        {
            return;
        }

        let key = (
            self.placeholder.clone(),
            self.font.clone(),
            None,
            0,
            font_epoch,
            self.layout_direction,
        );

        self.placeholder_shaped = self.shape_text(self.placeholder.clone(), None, key, false);
    }

    /// Gives the lines another height. Returns whether it is one.
    pub fn set_line_height(&mut self, height: Option<LineHeight>) -> bool {
        if self.line_height == height {
            return false;
        }

        self.line_height = height;
        self.shaped = None;
        self.placeholder_shaped = None;
        self.geometry_fresh = false;

        true
    }

    /// The height of a line of text in the font of the field.
    pub fn line_height(&self) -> f32 {
        let natural = self
            .fonts
            .as_ref()
            .and_then(|fonts| {
                let font = fonts.resolve(&self.font)?;

                Some(fonts.library().metrics(font)?.line_height(self.size()))
            })
            .filter(|height| *height > 0.0)
            .unwrap_or(self.size() * 1.36);

        match self.line_height {
            Some(LineHeight::Exact(height)) if height > 0.0 => height,
            Some(LineHeight::Multiple(multiple)) if multiple > 0.0 => natural * multiple,
            _ => natural,
        }
    }

    /// Where line `line` is in the text, and how high it and its text are.
    fn line(&self, line: usize) -> LineBounds {
        self.shaped
            .as_ref()
            .map(|shaped| shaped.layout.line_bounds(line))
            .filter(|bounds| bounds.height > 0.0)
            .unwrap_or_else(|| {
                let height = self.line_height();

                LineBounds {
                    ascent: self.size(),
                    height,
                    text_height: height,
                    ..LineBounds::default()
                }
            })
    }

    /// The height of all lines.
    fn content_height(&self) -> f32 {
        let last = self.line(usize::MAX);

        last.top + last.height
    }

    /// The height of as many lines as there have to be, of which the text has `lines`. A field that grows up to a
    /// number of lines has no more than that.
    fn least_height(&self, lines: usize) -> f32 {
        let least = if self.editor.is_area() {
            self.min_lines
        } else {
            self.min_lines.min(self.editor.max_lines())
        };

        if least <= 1 {
            return 0.0;
        }

        let there = lines.min(least);
        let last = self.line(there - 1);

        last.top + last.height + (least - there) as f32 * self.line_height()
    }

    /// The width that lines wrap at in a frame `width` wide, if they do.
    pub fn wrap_for(&self, width: f32) -> Option<f32> {
        self.editor
            .multiline()
            .then(|| (width - self.metrics.caret_width).max(1.0))
    }

    /// The width that lines wrap at in what is proposed, if it says one.
    pub fn wrap_for_proposal(&self, proposal: ProposedSize) -> Option<f32> {
        self.wrap_for(proposal.width.filter(|width| width.is_finite())?)
    }

    /// Tells the editor where the caret can stop, from the text as it is shaped now.
    pub fn refresh_geometry(&mut self) {
        let wrap = self.wrap_width;

        if !self.shape(wrap) {
            return;
        }

        let Some(shaped) = &self.shaped else {
            return;
        };

        let comp_len = self.editor.composition().len();
        let comp_at = if comp_len == 0 {
            0
        } else {
            self.replaced(self.editor.caret())
        };

        // Where the views are, found once and merged in O(N + M) with the caret stops (which are
        // sorted in ascending byte order).
        let mut views: Vec<(usize, usize, usize, isize)> = Vec::new();
        let mut shift = 0_isize;

        for piece in self.views() {
            let begin = (piece.range.start as isize + shift) as usize;

            views.push((begin, begin + OBJECT.len(), piece.range.start, shift));
            shift += OBJECT.len() as isize - piece.range.len() as isize;
        }

        let caret_stops = shaped.layout.caret_stops();
        let mut stops: Vec<Stop> = Vec::with_capacity(caret_stops.len());

        if self.editor.is_secure() {
            let bullet_len = crate::text::editor::BULLET.len_utf8();
            let text = self.editor.text();
            let mut char_bytes: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();

            char_bytes.push(text.len());

            for stop in caret_stops {
                let index = (stop.byte / bullet_len).min(char_bytes.len().saturating_sub(1));

                stops.push(Stop {
                    byte: char_bytes[index],
                    x: stop.x,
                    line: stop.line,
                });
            }

            let lines = shaped.layout.lines().len().max(1);

            self.editor.set_geometry(Geometry { stops, lines });
            self.geometry_fresh = true;

            return;
        }

        let mut next_view = 0;

        for stop in caret_stops {
            // Not inside the text of an input method, and not inside a view, which is one piece.
            let plain = if comp_len == 0 || stop.byte <= comp_at {
                stop.byte
            } else if stop.byte >= comp_at + comp_len {
                stop.byte - comp_len
            } else {
                continue;
            };

            while next_view < views.len() && plain >= views[next_view].1 {
                next_view += 1;
            }

            let byte = if let Some(&(begin, end, start, before)) = views.get(next_view) {
                if plain > begin && plain < end {
                    continue;
                }

                if plain == begin {
                    start
                } else {
                    (plain as isize - before).max(0) as usize
                }
            } else {
                (plain as isize - shift).max(0) as usize
            };

            stops.push(Stop {
                byte,
                x: stop.x,
                line: stop.line,
            });
        }

        // Where a line wraps, its end is the same place in the text as the start of the next one. The caret
        // is on the next one there, and does not stop at the end.
        stops.dedup_by(|next, end| {
            let same = next.byte == end.byte;

            if same {
                *end = *next;
            }

            same
        });

        let lines = shaped.layout.lines().len().max(1);

        self.editor.set_geometry(Geometry { stops, lines });
        self.geometry_fresh = true;
    }

    // --- Layout ---

    pub fn measure(&mut self, proposal: ProposedSize) -> Size {
        self.shape_placeholder();

        let multiline = self.editor.multiline();
        let caret_width = self.metrics.caret_width;

        // The width of the text on a line, wherever it is wrapped.
        self.shape(None);

        let natural_text = self
            .shaped
            .as_ref()
            .map_or(0.0, |shaped| shaped.layout.width());
        let natural_placeholder = self
            .placeholder_shaped
            .as_ref()
            .map_or(0.0, |shaped| shaped.layout.width());
        let natural = natural_text
            .max(natural_placeholder)
            .max(self.metrics.min_width)
            + caret_width;
        let width = proposal.width.filter(|w| w.is_finite()).unwrap_or(natural);

        if !multiline {
            return Size::new(width, self.content_height());
        }

        let wrap = self.wrap_for(width);

        self.shape(wrap);

        let lines = self
            .shaped
            .as_ref()
            .map_or(1, |shaped| shaped.layout.lines().len().max(1));

        if self.editor.is_area() {
            let height = proposal
                .height
                .filter(|h| h.is_finite())
                .unwrap_or_else(|| self.content_height());

            return Size::new(width, height.max(self.least_height(lines)));
        }

        let shown = lines.clamp(1, self.editor.max_lines());

        let last = self.line(shown - 1);

        Size::new(
            width,
            (last.top + last.height).max(self.least_height(lines)),
        )
    }

    /// The caret stop of what is shown at `byte`: where it is and on which line, which is the next one where a
    /// line wraps.
    fn stop_at(&self, byte: usize) -> (f32, usize) {
        let Some(shaped) = &self.shaped else {
            return (0.0, 0);
        };
        let stops = shaped.layout.caret_stops();
        let stop = stops
            .iter()
            .rfind(|stop| stop.byte <= byte)
            .or(stops.first());

        stop.map_or((0.0, 0), |stop| (stop.x, stop.line))
    }

    /// The caret as it is drawn: in what is shown, at the composition's cursor while composing.
    fn caret_stop(&self) -> (usize, f32, usize) {
        let mut byte = self.to_shown(self.editor.caret());

        if self.editor.composing() {
            byte += self.editor.composition_cursor();
        }

        let (x, line) = self.stop_at(byte);

        (byte, x, line)
    }

    /// Shapes the text as it is now for the width that it has, and tells the editor where the caret can stop.
    pub fn bring_up_to_date(&mut self) {
        let (_, rebuilt) = self.shape_checked(self.wrap_width);

        if rebuilt || !self.geometry_fresh {
            self.refresh_geometry();
        }
    }

    /// Places the text in `frame`: shapes it for the width, scrolls to keep the caret in sight and
    /// tells where the input method is to look.
    pub fn arranged(&mut self, frame: Rect) {
        self.frame = frame;
        self.wrap_width = self.wrap_for(frame.width);

        self.bring_up_to_date();

        let (caret_byte, caret_x, caret_line) = self.caret_stop();
        let line = self.line(caret_line);
        let content_width = self
            .shaped
            .as_ref()
            .map_or(0.0, |shaped| shaped.layout.width());

        if self.editor.multiline() {
            self.scroll.x = 0.0;

            let content = self.content_height();

            // The caret's line is kept in sight when the caret moved or the field changed, and
            // otherwise stays where the wheel put it.
            if caret_byte != self.revealed_caret || frame.height != self.revealed_height {
                if line.top < self.scroll.y {
                    self.scroll.y = line.top;
                } else if line.top + line.height > self.scroll.y + frame.height {
                    self.scroll.y = line.top + line.height - frame.height;
                }

                self.revealed_caret = caret_byte;
                self.revealed_height = frame.height;
            }

            self.scroll.y = self.scroll.y.clamp(0.0, (content - frame.height).max(0.0));
        } else {
            self.scroll.y = 0.0;

            let room = (frame.width - self.metrics.caret_width).max(0.0);

            if content_width <= room {
                self.scroll.x = 0.0;
            } else {
                if caret_x - self.scroll.x < 0.0 {
                    self.scroll.x = caret_x;
                } else if caret_x - self.scroll.x > room {
                    self.scroll.x = caret_x - room;
                }

                self.scroll.x = self.scroll.x.max(0.0).min((content_width - room).max(0.0));
            }
        }

        let area = Rect::new(
            frame.x,
            frame.y + line.top + line.text_top - self.scroll.y,
            frame.width,
            line.text_height,
        );

        self.input_area = Some((area, caret_x - self.scroll.x));
    }

    /// The active caret rectangle in the coordinate space the editor was laid out in.
    pub fn caret_rect(&self) -> Option<Rect> {
        if self.frame.width <= 0.0 && self.frame.height <= 0.0 {
            return None;
        }

        let (_, caret_x, caret_line) = self.caret_stop();
        let line = self.line(caret_line);

        Some(Rect::new(
            self.frame.x + caret_x - self.scroll.x,
            self.frame.y + line.top + line.text_top - self.scroll.y,
            self.metrics.caret_width.max(1.0),
            line.text_height,
        ))
    }

    /// Whether the text has a place.
    pub fn is_laid_out(&self) -> bool {
        self.shaped.is_some() && !self.frame.is_empty()
    }

    /// Where the character at `byte` of the text begins, as high as its line, in the coordinates that the field was
    /// laid out in, and how far from there it ends: less than 0 for one that is read to the left, and 0 at the end of
    /// a line. None before the text has a place itself.
    pub fn character_at(&self, byte: usize) -> Option<(Rect, f32)> {
        let shaped = self.shaped.as_ref().filter(|_| self.is_laid_out())?;

        let text = self.editor.text();
        let mut byte = byte.min(text.len());

        while !text.is_char_boundary(byte) {
            byte -= 1;
        }

        let byte = self.to_shown(byte);
        let stops = shaped.layout.caret_stops();
        // Where a line wraps, its end is the same place in the text as the start of the next one, which has the
        // character.
        let begins = stops.iter().rposition(|stop| stop.byte <= byte)?;
        let stop = stops[begins];
        let width = shaped.layout.character_width(begins);
        let line = self.line(stop.line);

        Some((
            Rect::new(
                self.frame.x + stop.x - self.scroll.x,
                self.frame.y + line.top - self.scroll.y,
                0.0,
                line.height,
            ),
            width,
        ))
    }

    /// Scrolls through lines the wheel shows, if there are more than fit.
    pub fn scroll_by(&mut self, dy: f32) -> bool {
        if !self.editor.multiline() || dy == 0.0 || !dy.is_finite() {
            return false;
        }

        let content = self.content_height();
        let to = (self.scroll.y + dy).clamp(0.0, (content - self.frame.height).max(0.0));

        if to == self.scroll.y {
            return false;
        }

        self.scroll.y = to;

        true
    }

    // --- Where a point is ---

    /// The place in the text nearest `point`, which is in the window.
    pub fn byte_at(&self, point: Point) -> usize {
        let x = point.x - self.frame.x + self.scroll.x;
        let y = point.y - self.frame.y + self.scroll.y;
        let last = self.editor.geometry().lines.saturating_sub(1);
        let line = self
            .shaped
            .as_ref()
            .map_or(0, |shaped| shaped.layout.line_at(y).min(last));

        self.editor
            .geometry()
            .byte_on_line(line, x, self.editor.caret())
    }

    // --- Painting ---

    /// Adds what the field draws in `frame` to `list`: the selection, the text or the placeholder, the
    /// underline of what an input method composes, and the caret, clipped to the frame. `views` is what
    /// the views in the text draw.
    pub fn paint(&mut self, list: &mut DisplayList, frame: Rect, views: Vec<Command>) {
        self.arranged(frame);
        self.shape_placeholder();

        let metrics = self.metrics;
        let colors = self.colors;
        let origin = Point::new(frame.x - self.scroll.x, frame.y - self.scroll.y);
        let mut children: Vec<Command> = Vec::new();
        let looks = self.looks();
        let mut over_views = Vec::new();

        // The backgrounds of styled runs are under the selection, which is under the text.
        if let Some(shaped) = &self.shaped
            && !looks.is_empty()
            && !self.editor.text().is_empty()
        {
            let look = TextLook::with_runs(colors.text, &looks);

            children.extend(run_backgrounds(
                &shaped.layout,
                &look,
                origin,
                frame.width,
                TextAlignment::Leading,
            ));
        }

        if self.focused && !self.editor.composing() && self.editor.has_selection() {
            over_views = self.paint_selection(&mut children, origin, frame.width);
        }

        if self.editor.text().is_empty() && !self.editor.composing() {
            self.paint_text(
                self.placeholder_shaped.as_ref(),
                (colors.placeholder, &[]),
                origin,
                list.scale,
                &mut children,
            );
        } else {
            let color = if self.enabled {
                colors.text
            } else {
                colors.disabled_text
            };

            self.paint_text(
                self.shaped.as_ref(),
                (color, &looks),
                origin,
                list.scale,
                &mut children,
            );
        }

        children.extend(views);
        children.append(&mut over_views);

        if self.editor.composing() {
            let at = self.to_shown(self.editor.caret());
            let (start_x, start_line) = self.stop_at(at);
            let (end_x, end_line) = self.stop_at(at + self.editor.composition().len());

            if start_line == end_line {
                let line = self.line(start_line);
                let y = origin.y + line.top + line.ascent + metrics.underline_offset;
                let snapped = (y * list.scale).round() / list.scale.max(f32::MIN_POSITIVE);

                children.push(solid(
                    Rect::new(
                        origin.x + start_x,
                        snapped,
                        end_x - start_x,
                        metrics.underline,
                    ),
                    if self.enabled {
                        colors.text
                    } else {
                        colors.disabled_text
                    },
                ));
            }
        }

        let selecting = self.editor.has_selection() && !self.editor.composing();

        if self.focused && self.enabled && !selecting {
            let (_, caret_x, caret_line) = self.caret_stop();
            let line = self.line(caret_line);
            let elapsed = (seconds_now() - self.blink_start).max(0.0);
            let phase = (elapsed / BLINK_HALF_PERIOD).floor();

            if phase as i64 % 2 == 0 {
                let x = origin.x + caret_x;
                let x = (x * list.scale).round() / list.scale.max(f32::MIN_POSITIVE);

                children.push(solid(
                    Rect::new(
                        x,
                        origin.y + line.top + line.text_top,
                        metrics.caret_width,
                        line.text_height,
                    ),
                    colors.tint,
                ));
            }

            // Another frame when the caret shows or hides next.
            list.wake_at(self.blink_start + (phase + 1.0) as f64 * BLINK_HALF_PERIOD);
        }

        let clip = Rect::new(
            frame.x - metrics.caret_width,
            frame.y,
            frame.width + 2.0 * metrics.caret_width,
            frame.height,
        );

        list.commands.push(Command::Clip(Clip {
            rect: clip,
            radii: CornerRadii::all(0.0),
            children,
        }));
    }

    /// Adds the selection to `children`, but where the views in the text are: what is given back goes over
    /// them.
    fn paint_selection(
        &self,
        children: &mut Vec<Command>,
        origin: Point,
        width: f32,
    ) -> Vec<Command> {
        let Some(shaped) = &self.shaped else {
            return Vec::new();
        };

        let (start, end) = self.editor.selection();
        let selection = selection_of(
            &shaped.layout,
            &shaped.shown,
            self.to_shown(start)..self.to_shown(end),
            self.views()
                .map(|piece| self.to_shown(piece.range.start)..self.to_shown(piece.range.end)),
            (width, TextAlignment::Leading),
        );
        let drawn = |rect: &Rect| solid(rect.translated(origin.x, origin.y), self.colors.selection);

        children.extend(selection.under.iter().map(drawn));

        selection.over.iter().map(drawn).collect()
    }

    fn paint_text(
        &self,
        shaped: Option<&Shaped>,
        (color, looks): (Color, &[RunLook]),
        origin: Point,
        scale: f32,
        children: &mut Vec<Command>,
    ) {
        let (Some(shaped), Some(fonts)) = (shaped, &self.fonts) else {
            return;
        };

        let look = TextLook::with_runs(color, looks);

        children.extend(run_lines(
            &shaped.layout,
            &look,
            origin,
            self.frame.width,
            TextAlignment::Leading,
            scale,
        ));
        children.extend(GlyphRun::from_layout_with(
            fonts.library(),
            &shaped.layout,
            FieldKind::Multi,
            &look,
            origin,
            self.frame.width,
            TextAlignment::Leading,
            scale,
        ));
    }

    /// Where the tree can be told that the field changed.
    pub fn tree(&self) -> Option<crate::tree::TreeRef> {
        self.tree.as_ref().and_then(WeakTreeRef::upgrade)
    }
}

/// A rectangle filled with `color`, with square corners.
fn solid(rect: Rect, color: Color) -> Command {
    Command::Rect(RectCommand {
        rect,
        radii: CornerRadii::all(0.0),
        fill: ShapeStyle::Color(color),
        border: Color::CLEAR,
        border_width: 0.0,
    })
}

/// The state that the element and the handler of a field share.
pub(crate) type Shared = Rc<RefCell<FieldState>>;
