//! Formatting: a function of an app's that is given a text and says what is different about parts of it,
//! for a text that is shown and for one that is edited.

use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::layout::Layout;
use crate::text::Text;
use crate::text::font::Font;
use crate::text::typography::FontChange;
use crate::tree::{ElementId, WeakTreeRef};
use crate::view::{IntoView, LowerContext, View};
use elg_geometry::{Point, ProposedSize, Rect};
use elg_paint::{Color, ShapeStyle, TextDecoration};
use elg_reactive::{Tracker, tracker};
use elg_text::{Placeholder, TextAlignment, TextLayout};
use std::cell::{Cell, RefCell};
use std::ops::{Bound, Deref, Range, RangeBounds};
use std::rc::Rc;

/// The text that a function given to [`Text::format`], [`TextField::format`](crate::TextField::format) or
/// [`TextArea::format`](crate::TextArea::format) formats. It reads as the `&str` that it is, and ranges are
/// in bytes of it, as those of `str::find` and of a regular expression are.
///
/// ```ignore
/// fn mentions(text: &TextFormat) {
///     for (at, name) in text.match_indices("@everyone") {
///         text.style(at..at + name.len(), |name| name.bold());
///     }
/// }
/// ```
pub struct TextFormat {
    text: String,
    styles: RefCell<Vec<(Range<usize>, Text)>>,
    views: RefCell<Vec<(Range<usize>, View)>>,
    hanging: RefCell<Vec<Range<usize>>>,
}

impl TextFormat {
    fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            styles: RefCell::default(),
            views: RefCell::default(),
            hanging: RefCell::default(),
        }
    }

    /// Shows the text in `range` in another style: `style` is given a [`Text`], and what it sets on it is
    /// what is different. Styles of ranges that overlap add up, and where they say different things about
    /// the same, the later one wins.
    ///
    /// What is about lines and not about letters (the line limit, the spacing, the alignment), the shadow
    /// and the outline are those of the whole text.
    pub fn style(&self, range: impl RangeBounds<usize>, style: impl FnOnce(Text) -> Text) {
        let range = self.within(range);
        let styled = style(Text::new(self.text[range.clone()].to_owned()));

        if !range.is_empty() {
            self.styles.borrow_mut().push((range, styled));
        }
    }

    /// Shows `view` in the place of the text in `range`, which stays what the text is: what is copied, and
    /// what the binding of an input holds. In an input the range is one piece, that the caret goes around
    /// and Backspace deletes whole.
    ///
    /// In a text that is shown, a [`Text`] and a [`Link`](crate::Link) flow and wrap with what is around
    /// them, and any other view is in the line as one piece. A range that is empty, or overlaps one that
    /// begins before it and is replaced, is left as it is.
    pub fn replace(&self, range: impl RangeBounds<usize>, view: impl IntoView) {
        let range = self.within(range);

        if !range.is_empty() {
            self.views.borrow_mut().push((range, view.into_view()));
        }
    }

    /// Has the lines that the paragraph of `range` wraps to begin where `range` ends, and not where the
    /// paragraph does: the lines of an item in a list are below its words, and not below its bullet.
    pub fn hang(&self, range: impl RangeBounds<usize>) {
        let range = self.within(range);

        if !range.is_empty() {
            self.hanging.borrow_mut().push(range);
        }
    }

    /// The range cut back to the text, and to the characters in it: one that includes its end has all of the
    /// character there.
    fn within(&self, range: impl RangeBounds<usize>) -> Range<usize> {
        let inside = |byte: usize| {
            let mut byte = byte.min(self.text.len());

            while !self.text.is_char_boundary(byte) {
                byte -= 1;
            }

            byte
        };
        // Where the character ends that `byte` is in.
        let after = |byte: usize| {
            let start = inside(byte);
            let character = self.text[start..].chars().next();

            start + character.map_or(0, char::len_utf8)
        };
        let start = match range.start_bound() {
            Bound::Included(start) => inside(*start),
            Bound::Excluded(start) => after(*start),
            Bound::Unbounded => 0,
        };
        let end = match range.end_bound() {
            Bound::Included(end) => after(*end),
            Bound::Excluded(end) => inside(*end),
            Bound::Unbounded => self.text.len(),
        };

        start..end.max(start)
    }
}

impl Deref for TextFormat {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

/// A function that formats a text.
pub(crate) type Format = Rc<dyn Fn(&TextFormat)>;

/// What a view is changed to be before it is mounted.
pub(crate) type Wrap = Rc<dyn Fn(View) -> View>;

/// What a part of a text has of its own; what is none is the text's.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct PartStyle {
    pub font: FontChange,
    pub fill: Option<ShapeStyle>,
    pub highlight: Option<Color>,
    pub tracking: Option<f32>,
    pub underline: Option<Option<TextDecoration>>,
    pub strikethrough: Option<Option<TextDecoration>>,
    /// The lines that its paragraph wraps to begin where it ends.
    pub hangs: bool,
}

impl PartStyle {
    /// What `text` sets, in `environment`. The reads are tracked.
    fn of(text: &Text, environment: &EnvironmentValues) -> Self {
        fn read<T: Clone + 'static>(
            prop: &Option<Prop<T>>,
            environment: &EnvironmentValues,
        ) -> Option<T> {
            prop.as_ref().map(|prop| prop.get(environment))
        }

        Self {
            font: text.font.changes(environment),
            fill: read(&text.foreground, environment),
            highlight: read(&text.highlight, environment),
            tracking: read(&text.style.tracking, environment),
            underline: read(&text.style.underline, environment),
            strikethrough: read(&text.style.strikethrough, environment),
            hangs: false,
        }
    }

    /// Both, where `later` wins.
    fn with(&self, later: &Self) -> Self {
        Self {
            font: self.font.with(&later.font),
            fill: later.fill.clone().or_else(|| self.fill.clone()),
            highlight: later.highlight.or(self.highlight),
            tracking: later.tracking.or(self.tracking),
            underline: later.underline.clone().or_else(|| self.underline.clone()),
            strikethrough: later
                .strikethrough
                .clone()
                .or_else(|| self.strikethrough.clone()),
            hangs: later.hangs || self.hangs,
        }
    }

    /// The font of the part, in a text whose font is `base`.
    pub fn font(&self, base: &Font) -> Font {
        self.font.on(base)
    }
}

/// A range of the text that is not shown as the rest is.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Piece {
    pub range: Range<usize>,
    pub style: PartStyle,
    /// The number of the view that is in its place, if one is.
    pub view: Option<usize>,
}

/// What names a view from one run of the function to the next: the text that it is in the place of, and
/// how many of the same text are before it.
type ViewKey = (String, usize);

struct Replacement {
    key: ViewKey,
    view: View,
}

struct Mounted {
    key: ViewKey,
    view: View,
    element: ElementId,
}

/// What a function made of the text of an element, and the views of it that are the element's children.
pub(crate) struct Formatting {
    format: Format,
    /// What the function reads, which has it run again.
    reads: Tracker,
    /// Something that it read has changed since.
    changed: Rc<Cell<bool>>,
    tree: WeakTreeRef,
    environment: EnvironmentValues,
    wrap: Wrap,
    /// The element whose text it is.
    element: ElementId,
    /// The text that the pieces are of. None: the function is to be run again.
    text: Option<String>,
    pieces: Vec<Piece>,
    views: Vec<Replacement>,
    mounted: Vec<Mounted>,
    /// The views are not yet those that are mounted.
    stale: bool,
    /// Rises when the pieces are others.
    generation: u64,
}

impl Formatting {
    /// For the text of `element`, which is asked to be laid out again when something changes that `format`
    /// reads. Must be called while a scope is current, which owns the tracking.
    pub fn new(
        format: Format,
        wrap: Wrap,
        element: ElementId,
        context: &LowerContext,
    ) -> Rc<RefCell<Self>> {
        let changed: Rc<Cell<bool>> = Rc::default();
        let (told, tree) = (changed.clone(), context.tree().downgrade());
        let reads = tracker(move || {
            told.set(true);

            if let Some(tree) = tree.upgrade() {
                tree.invalidate_layout(element);
            }
        });

        Rc::new(RefCell::new(Self {
            format,
            reads,
            changed,
            tree: context.tree().downgrade(),
            environment: context.environment().clone(),
            wrap,
            element,
            text: None,
            pieces: Vec::new(),
            views: Vec::new(),
            mounted: Vec::new(),
            stale: false,
            generation: 0,
        }))
    }

    /// Has another function, in another environment, format the text from now on.
    pub fn replace(&mut self, format: Format, wrap: Wrap, context: &LowerContext) {
        self.format = format;
        self.wrap = wrap;
        self.environment = context.environment().clone();
        self.text = None;
    }

    /// Runs the function when it has not been run for `text`, or something that it read has changed. What
    /// it throws is the app's to handle, and leaves the text as it is.
    pub fn refresh(&mut self, text: &str) {
        if !self.changed.replace(false) && self.text.as_deref() == Some(text) {
            return;
        }

        let format = self.format.clone();
        let environment = self.environment.clone();
        let mut made = None;

        self.reads.track(|| {
            elg_core::run_app_code(elg_core::AppCode::Callback, || {
                let given = TextFormat::new(text);

                format(&given);

                let hanging = PartStyle {
                    hangs: true,
                    ..PartStyle::default()
                };
                let styles: Vec<(Range<usize>, PartStyle)> = given
                    .styles
                    .take()
                    .into_iter()
                    .map(|(range, text)| (range, PartStyle::of(&text, &environment)))
                    .chain(
                        given
                            .hanging
                            .take()
                            .into_iter()
                            .map(|range| (range, hanging.clone())),
                    )
                    .collect();

                made = Some((styles, given.views.take()));
            });
        });

        let (styles, views) = made.unwrap_or_default();
        let views = in_order(views);
        let pieces = pieces(&styles, &views);

        if pieces != self.pieces {
            self.pieces = pieces;
            self.generation += 1;
        }

        self.stale |= !views.is_empty() || !self.mounted.is_empty();
        self.views = named(text, views);
        self.text = Some(text.to_owned());
    }

    /// Forgets what was made of the text, which is not to be shown.
    pub fn clear(&mut self) {
        if !self.pieces.is_empty() {
            self.pieces.clear();
            self.generation += 1;
        }

        self.stale |= !self.mounted.is_empty();
        self.views.clear();
        self.text = None;
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The element of view number `view`, once it is made.
    pub fn element_of(&self, view: usize) -> Option<ElementId> {
        let key = &self.views.get(view)?.key;

        self.mounted
            .iter()
            .find(|mounted| mounted.key == *key)
            .map(|mounted| mounted.element)
    }

    /// Whether the views have to be made the children of the element, which [`sync`] does.
    pub fn is_stale(&self) -> bool {
        self.stale
    }
}

/// Makes the views the children of the element: those there were before are updated in place, by the text
/// they are in the place of. Done outside a layout, which has the tree.
pub(crate) fn sync(formatting: &Rc<RefCell<Formatting>>) {
    let (tree, environment, wrap, element, views, mut before) = {
        let mut formatting = formatting.borrow_mut();

        if !std::mem::take(&mut formatting.stale) {
            return;
        }

        let views: Vec<(ViewKey, View)> = formatting
            .views
            .iter()
            .map(|made| (made.key.clone(), made.view.clone()))
            .collect();

        (
            formatting.tree.upgrade(),
            formatting.environment.clone(),
            formatting.wrap.clone(),
            formatting.element,
            views,
            std::mem::take(&mut formatting.mounted),
        )
    };
    let Some(tree) = tree else {
        return;
    };
    let context = LowerContext::new(tree.clone(), environment);
    let mut mounted = Vec::with_capacity(views.len());
    let mut others = false;

    for (key, view) in views {
        let view = wrap(view);
        let kept = before
            .iter()
            .position(|mounted| mounted.key == key && tree.contains(mounted.element));

        let made = match kept {
            Some(index) => {
                let old = before.swap_remove(index);
                let place = tree
                    .children(element)
                    .iter()
                    .position(|child| *child == old.element);

                view.update_child(&old.view, element, old.element, &context);

                place.and_then(|place| tree.children(element).get(place).copied())
            }
            None => None,
        };
        let made = made.unwrap_or_else(|| {
            let made = view.lower_owned(&context);

            tree.attach(element, made);
            others = true;

            made
        });

        mounted.push(Mounted {
            key,
            view,
            element: made,
        });
    }

    for gone in before {
        tree.remove(gone.element);
        others = true;
    }

    // The keyboard and a screen reader go through them as the text does.
    let order: Vec<ElementId> = mounted.iter().map(|mounted| mounted.element).collect();

    tree.set_child_order(element, &order);
    formatting.borrow_mut().mounted = mounted;

    if others {
        tree.invalidate_layout(element);
    }
}

/// The views in the order of their ranges, without those that begin inside the range of one before.
fn in_order(mut views: Vec<(Range<usize>, View)>) -> Vec<(Range<usize>, View)> {
    views.sort_by_key(|(range, _)| range.start);

    let mut end = 0;

    views.retain(|(range, _)| {
        let free = range.start >= end;

        if free {
            end = range.end;
        }

        free
    });

    views
}

fn named(text: &str, views: Vec<(Range<usize>, View)>) -> Vec<Replacement> {
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();

    views
        .into_iter()
        .map(|(range, view)| {
            let count = seen.entry(&text[range.clone()]).or_default();
            let key = (text[range].to_owned(), *count);

            *count += 1;

            Replacement { key, view }
        })
        .collect()
}

/// The text cut where a style or a view begins or ends, with what is different about each part; the parts
/// about which nothing is are left out.
fn pieces(styles: &[(Range<usize>, PartStyle)], views: &[(Range<usize>, View)]) -> Vec<Piece> {
    let mut cuts: Vec<usize> = styles
        .iter()
        .map(|(range, _)| range)
        .chain(views.iter().map(|(range, _)| range))
        .flat_map(|range| [range.start, range.end])
        .collect();

    cuts.sort_unstable();
    cuts.dedup();

    let mut begins: Vec<usize> = (0..styles.len()).collect();

    begins.sort_by_key(|index| styles[*index].0.start);

    let mut begins = begins.into_iter().peekable();
    // The styles that go on, in the order they were given.
    let mut open: Vec<usize> = Vec::new();
    let mut next_view = 0;
    let mut found: Vec<Piece> = Vec::new();

    for cut in cuts.windows(2) {
        let range = cut[0]..cut[1];

        open.retain(|index| styles[*index].0.end > range.start);

        while let Some(index) = begins.next_if(|index| styles[*index].0.start <= range.start) {
            let place = open.partition_point(|other| *other < index);

            open.insert(place, index);
        }

        while views
            .get(next_view)
            .is_some_and(|(view, _)| view.end <= range.start)
        {
            next_view += 1;
        }

        let view = views
            .get(next_view)
            .filter(|(view, _)| view.start <= range.start);
        let style = open.iter().fold(PartStyle::default(), |style, index| {
            style.with(&styles[*index].1)
        });

        if let Some((whole, _)) = view {
            // What is in the place of the range is one piece, in the style that its start is in.
            if whole.start == range.start {
                found.push(Piece {
                    range: whole.clone(),
                    style,
                    view: Some(next_view),
                });
            }
        } else if !open.is_empty() {
            found.push(Piece {
                range,
                style,
                view: None,
            });
        }
    }

    found
}

/// The room that the view `child` has on a line whose text is `line_height` high, in a column of `width`,
/// and what it is offered for it: a view that has no height of its own is as high as the line, and one
/// that is wider than the column is offered the column.
pub(crate) fn room_of(
    layout: &mut Layout<'_>,
    child: ElementId,
    line_height: f32,
    width: Option<f32>,
) -> (Placeholder, ProposedSize) {
    let mut offer = ProposedSize {
        width: None,
        height: Some(line_height),
    };
    let mut size = layout.size_that_fits(child, offer);

    if let Some(width) = width.filter(|width| size.width > *width) {
        offer.width = Some(width);
        size = layout.size_that_fits(child, offer);
    }

    let room = Placeholder {
        width: size.width,
        height: size.height,
        baseline: layout.text_baseline(child, offer, false),
    };

    (room, offer)
}

/// The place that `room`, which is what run number `run` of `text` is, has in a frame `width` wide: its
/// top-left corner, from that of the text. None where a line limit cut it off.
pub(crate) fn corner_of(
    text: &TextLayout,
    run: usize,
    room: &Placeholder,
    width: f32,
    alignment: TextAlignment,
) -> Option<Point> {
    text.lines().iter().enumerate().find_map(|(index, line)| {
        let glyph = line
            .glyphs
            .iter()
            .find(|glyph| glyph.run as usize == run + 1)?;
        let bounds = line.bounds;
        let above = room.above_baseline(bounds.ascent - bounds.text_top, bounds.text_height);

        Some(Point::new(
            text.line_offset(index, width, alignment) + glyph.x,
            bounds.top + bounds.ascent - above,
        ))
    })
}

/// Where a selection is drawn, from the corner of the text: under the letters, and over the views in it,
/// which can have a background of their own.
pub(crate) struct SelectionRects {
    pub under: Vec<Rect>,
    pub over: Vec<Rect>,
}

/// Where the selection of `selected` is drawn in `text`, which shows `shown` in a frame `width` wide.
/// `views` are the ranges that the views in it have in what is shown.
pub(crate) fn selection_of(
    text: &TextLayout,
    shown: &str,
    selected: Range<usize>,
    views: impl Iterator<Item = Range<usize>>,
    (width, alignment): (f32, TextAlignment),
) -> SelectionRects {
    let rects = |range: Range<usize>| {
        text.selection_rects(
            range.start,
            range.end,
            shown,
            width,
            alignment,
            text.font_size(),
        )
    };
    let over: Vec<Rect> = views
        .filter(|view| view.start >= selected.start && view.end <= selected.end)
        .flat_map(rects)
        .collect();
    let mut under = Vec::new();

    for rect in rects(selected) {
        let mut on_line: Vec<&Rect> = over.iter().filter(|view| view.y == rect.y).collect();
        let mut x = rect.x;

        on_line.sort_by(|a, b| a.x.total_cmp(&b.x));

        for view in on_line {
            if view.x > x {
                under.push(Rect::new(x, rect.y, view.x - x, rect.height));
            }

            x = x.max(view.x + view.width);
        }

        if rect.x + rect.width > x {
            under.push(Rect::new(x, rect.y, rect.x + rect.width - x, rect.height));
        }
    }

    SelectionRects { under, over }
}
