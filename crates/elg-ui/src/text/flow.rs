//! What a text that has views in it, or a format, is laid out and drawn as: one text, in runs, with room
//! left for what is not text.

use crate::controls::control::ControlElement;
use crate::layout::Layout;
use crate::text::format::{PartStyle, Piece, corner_of, room_of};
use crate::text::{TextData, TextElement};
use crate::tree::{ElementId, ElementKind};
use elg_geometry::{Point, ProposedSize, Rect};
use elg_paint::TextDecoration;
use elg_render::display::RunLook;
use elg_text::{FontId, Placeholder, StyledRun, TextAlignment, TextLayout};
use std::any::Any;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// The character that stands for a view in a text.
pub(crate) const OBJECT: &str = "\u{FFFC}";

/// A text made of its own content and of what is in the views in it.
#[derive(Default)]
pub(crate) struct Flow {
    /// What is shown, with [`OBJECT`] for each view that is one piece.
    pub text: String,
    pub runs: Vec<StyledRun>,
    /// One for each run.
    spans: Vec<Span>,
    parts: Vec<Part>,
    /// In text order; one inside another is after it.
    stands: Vec<Stand>,
    /// The elements whose text is in this one.
    texts: Vec<ElementId>,
}

/// Whose look a run has.
struct Span {
    /// The text in a view, or none for that of the flow itself.
    of: Option<Rc<RefCell<TextData>>>,
    style: PartStyle,
}

/// A view in the text.
struct Part {
    child: ElementId,
    /// Its first run, and the one after its last.
    runs: Range<usize>,
    kind: PartKind,
}

enum PartKind {
    /// It is one piece.
    Whole {
        room: Placeholder,
        offer: ProposedSize,
    },
    /// Its text is part of the text: that of `text`, in `controls` that take presses on it.
    Flowing { controls: Vec<ElementId> },
}

/// A stretch of what is shown that stands for something else.
struct Stand {
    range: Range<usize>,
    /// What is copied for it.
    copied: String,
    /// What a screen reader says for it, where that is not what is shown.
    named: Option<String>,
}

/// Where a view in a text is, from the corner of the text.
pub(crate) struct Shown {
    pub child: ElementId,
    /// The places on the lines that it is on, of one whose text flows. Empty: it is where its frame is.
    pub places: Vec<Rect>,
}

/// What a text in another is.
#[derive(Default)]
pub(crate) struct WithinText {
    /// What a screen reader is told where the text is in a control. Elsewhere the text around says it.
    /// Found with the names of the views, once all is placed.
    pub label: Option<String>,
}

impl Flow {
    /// The text of `data`, whose element is `id`, for a column of `width`. None where it has no font.
    pub fn of(
        data: &TextData,
        id: ElementId,
        width: Option<f32>,
        layout: &mut Layout<'_>,
    ) -> Option<Self> {
        let fonts = data.fonts.as_ref()?;
        let font = fonts.resolve(&data.font)?;
        let size = data.font.size();
        let mut gathering = Gathering {
            outer: data,
            font,
            line_height: fonts.library().metrics(font)?.line_height(size),
            width: width.filter(|width| width.is_finite()),
            flow: Self::default(),
        };

        gathering.add_text(data, None, id, layout);

        Some(gathering.flow)
    }

    /// The looks of the runs, in the text `outer`, and whether one of them is on its way to another.
    pub fn looks(&self, outer: &TextData) -> (Vec<RunLook>, bool) {
        let own_or = |own: &Option<Option<TextDecoration>>, outer: &Option<TextDecoration>| {
            own.clone().unwrap_or_else(|| outer.clone())
        };
        let mut animating = false;
        let looks = self
            .spans
            .iter()
            .map(|span| {
                let own = span.of.as_ref().map(|of| of.borrow());
                let data = own.as_deref().unwrap_or(outer);
                let style = &span.style;

                animating |= data.fill.animating();

                RunLook {
                    fill: Some(style.fill.clone().unwrap_or_else(|| data.fill.current())),
                    background: style.highlight.or(data.highlight),
                    underline: own_or(&style.underline, &data.style.underline),
                    strikethrough: own_or(&style.strikethrough, &data.style.strikethrough),
                }
            })
            .collect();

        (looks, animating)
    }

    /// The ranges that the views that are one piece have in what is shown.
    pub fn views(&self) -> impl Iterator<Item = Range<usize>> {
        self.parts
            .iter()
            .filter(|part| matches!(part.kind, PartKind::Whole { .. }))
            .filter_map(|part| Some(self.runs.get(part.runs.start)?.range.clone()))
    }

    /// The elements whose text is in this one, the element of the text itself first.
    pub fn texts(&self) -> &[ElementId] {
        &self.texts
    }

    /// Places the views where `text`, which is what the flow was laid out as in `bounds`, has them, and
    /// says where those are that take presses and draw.
    pub fn place(
        &self,
        text: &TextLayout,
        bounds: Rect,
        alignment: TextAlignment,
        layout: &mut Layout<'_>,
    ) -> Vec<Shown> {
        let mut shown = Vec::new();
        let places = places_of(text, self.runs.len(), bounds.width, alignment);

        for part in &self.parts {
            match &part.kind {
                PartKind::Whole { room, offer } => {
                    let run = part.runs.start;
                    let Some(corner) = corner_of(text, run, room, bounds.width, alignment) else {
                        continue;
                    };

                    // The letters around it are not glided to where they go, so it is not either.
                    layout.place_snapping(
                        part.child,
                        Point::new(bounds.x + corner.x, bounds.y + corner.y),
                        *offer,
                    );
                    shown.push(Shown {
                        child: part.child,
                        places: Vec::new(),
                    });
                }
                PartKind::Flowing { controls } => {
                    let places = joined(&places[part.runs.clone()]);
                    let Some(around) = places.iter().copied().reduce(|a, b| a.union(b)) else {
                        continue;
                    };

                    layout.place_snapping(
                        part.child,
                        Point::new(bounds.x + around.x, bounds.y + around.y),
                        ProposedSize {
                            width: Some(around.width),
                            height: Some(around.height),
                        },
                    );

                    for control in controls {
                        layout.with_kind(*control, |kind| {
                            if let Some(control) = element::<ControlElement>(kind) {
                                control.set_places(
                                    places
                                        .iter()
                                        .map(|place| place.translated(-around.x, -around.y))
                                        .collect(),
                                );
                            }
                        });
                    }

                    if !controls.is_empty() || !is_text(layout, part.child) {
                        shown.push(Shown {
                            child: part.child,
                            places,
                        });
                    }
                }
            }
        }

        shown
    }

    /// Finds out what the views that are one piece say, for a screen reader and for what is copied.
    pub fn name(&mut self, layout: &Layout<'_>) {
        for part in &self.parts {
            let (PartKind::Whole { .. }, Some(run)) = (&part.kind, self.runs.get(part.runs.start))
            else {
                continue;
            };
            let name = name_of(layout, part.child);

            if let Some(stand) = self
                .stands
                .iter_mut()
                .rfind(|stand| stand.range == run.range)
            {
                // The one that was made for the view, which copies as what it says; one that is in the
                // place of a text copies as that text.
                if stand.named.as_deref() == Some("") {
                    if stand.copied.is_empty() {
                        stand.copied.clone_from(&name);
                    }

                    stand.named = Some(name);
                }
            }
        }

        for part in &self.parts {
            let (PartKind::Flowing { controls }, Some(inner)) =
                (&part.kind, text_in(layout, part.child))
            else {
                continue;
            };
            let label = (!controls.is_empty()).then(|| match &self.runs[part.runs.clone()] {
                [first, .., last] => self.said(first.range.start, last.range.end),
                [only] => self.said(only.range.start, only.range.end),
                [] => String::new(),
            });

            inner.data.borrow_mut().within = Some(WithinText { label });
        }
    }

    /// What is copied of the bytes from `start` to `end` of what is shown.
    pub fn copied(&self, start: usize, end: usize) -> String {
        self.told(start, end, |stand| Some(&stand.copied))
    }

    /// What a screen reader says for the text.
    pub fn label(&self) -> String {
        self.said(0, self.text.len())
    }

    /// The same for the bytes from `start` to `end` of what is shown.
    fn said(&self, start: usize, end: usize) -> String {
        self.told(start, end, |stand| stand.named.as_ref())
    }

    /// What is shown from `start` to `end`, with what `other` gives for the stretches that stand for
    /// something else.
    fn told(&self, start: usize, end: usize, other: impl Fn(&Stand) -> Option<&String>) -> String {
        let mut told = String::new();
        let mut at = start;

        for stand in &self.stands {
            // Not in the range, or in one that was told.
            if stand.range.end <= at || stand.range.start >= end {
                continue;
            }

            let Some(other) = other(stand) else {
                continue;
            };

            told.push_str(self.text.get(at..stand.range.start).unwrap_or_default());
            told.push_str(other);

            at = stand.range.end;
        }

        told.push_str(self.text.get(at..end).unwrap_or_default());

        told
    }
}

struct Gathering<'a> {
    outer: &'a TextData,
    font: FontId,
    line_height: f32,
    width: Option<f32>,
    flow: Flow,
}

impl Gathering<'_> {
    /// Adds the content of the text `data` and the views in it. `shared` is what it is known by, where it
    /// is not the text that the flow is of.
    fn add_text(
        &mut self,
        data: &TextData,
        shared: Option<&Rc<RefCell<TextData>>>,
        id: ElementId,
        layout: &mut Layout<'_>,
    ) {
        self.flow.texts.push(id);

        match &data.formatting {
            Some(formatting) => {
                let mut at = 0;
                let count = {
                    let mut formatting = formatting.borrow_mut();

                    formatting.refresh(&data.content);

                    if formatting.is_stale() {
                        layout.request_sync(id);
                    }

                    formatting.pieces().len()
                };

                for index in 0..count {
                    let (piece, element) = {
                        let formatting = formatting.borrow();
                        let piece: Piece = formatting.pieces()[index].clone();
                        let element = piece.view.and_then(|view| formatting.element_of(view));

                        (piece, element)
                    };
                    let range = piece.range.clone();

                    self.add_run(
                        &data.content[at..range.start],
                        (data, shared),
                        PartStyle::default(),
                    );

                    match (piece.view, element) {
                        (None, _) => {
                            self.add_run(&data.content[range.clone()], (data, shared), piece.style)
                        }
                        (Some(_), Some(element)) => self.add_view(
                            element,
                            shared,
                            piece.style,
                            Some(&data.content[range.clone()]),
                            layout,
                        ),
                        // It is made after this layout, and the text is laid out again with it.
                        (Some(_), None) => {}
                    }

                    at = range.end;
                }

                self.add_run(&data.content[at..], (data, shared), PartStyle::default());
            }
            None => self.add_run(&data.content, (data, shared), PartStyle::default()),
        }

        if let Some(views) = data.views {
            for child in layout.layout_children(views) {
                self.add_view(child, shared, PartStyle::default(), None, layout);
            }
        }
    }

    /// Adds `text`, which is of the text `data`, in `style`.
    fn add_run(
        &mut self,
        text: &str,
        (data, shared): (&TextData, Option<&Rc<RefCell<TextData>>>),
        style: PartStyle,
    ) {
        if text.is_empty() {
            return;
        }

        let start = self.flow.text.len();

        self.flow.text.push_str(text);

        let font = style.font(&data.font);
        let tracking = style.tracking.unwrap_or(data.style.tracking);
        let face = data
            .fonts
            .as_ref()
            .and_then(|fonts| fonts.resolve(&font))
            .unwrap_or(self.font);

        self.flow.runs.push(StyledRun {
            size: (font.size() != self.outer.font.size()).then_some(font.size()),
            tracking: (tracking != self.outer.style.tracking).then_some(tracking),
            hangs: style.hangs,
            features: font.font_features().to_vec(),
            ..StyledRun::new(start..self.flow.text.len(), face)
        });
        self.flow.spans.push(Span {
            of: shared.cloned(),
            style,
        });
    }

    /// Adds the view `child` of the text that is known by `shared`, in the place of the text `instead` if
    /// it is in that of one.
    fn add_view(
        &mut self,
        child: ElementId,
        shared: Option<&Rc<RefCell<TextData>>>,
        style: PartStyle,
        instead: Option<&str>,
        layout: &mut Layout<'_>,
    ) {
        let (start, first_run) = (self.flow.text.len(), self.flow.runs.len());

        if let Some(inner) = text_in(layout, child) {
            let stand = instead.map(|instead| {
                self.flow.stands.push(Stand {
                    range: start..start,
                    copied: instead.to_owned(),
                    named: None,
                });

                self.flow.stands.len() - 1
            });

            {
                // A view that is somehow in itself has no text of its own.
                let Ok(within) = inner.data.try_borrow() else {
                    return;
                };

                self.add_text(&within, Some(&inner.data), inner.id, layout);
            }

            if let Some(stand) = stand {
                self.flow.stands[stand].range.end = self.flow.text.len();
            }

            inner
                .data
                .borrow_mut()
                .within
                .get_or_insert_with(WithinText::default);
            self.flow.parts.push(Part {
                child,
                runs: first_run..self.flow.runs.len(),
                kind: PartKind::Flowing {
                    controls: inner.controls,
                },
            });

            return;
        }

        let (room, offer) = room_of(layout, child, self.line_height, self.width);

        self.flow.text.push_str(OBJECT);

        let range = start..self.flow.text.len();

        self.flow.stands.push(Stand {
            range: range.clone(),
            copied: instead.unwrap_or_default().to_owned(),
            named: Some(String::new()),
        });
        self.flow.runs.push(StyledRun {
            placeholder: Some(room),
            hangs: style.hangs,
            ..StyledRun::new(range, self.font)
        });
        self.flow.spans.push(Span {
            of: shared.cloned(),
            style,
        });
        self.flow.parts.push(Part {
            child,
            runs: first_run..first_run + 1,
            kind: PartKind::Whole { room, offer },
        });
    }
}

/// The text that is all there is in a view, and what is around it.
struct Inner {
    id: ElementId,
    data: Rc<RefCell<TextData>>,
    controls: Vec<ElementId>,
}

fn element<K: ElementKind>(kind: &dyn ElementKind) -> Option<&K> {
    let kind: &dyn Any = kind;

    kind.downcast_ref::<K>()
}

fn is_text(layout: &Layout<'_>, id: ElementId) -> bool {
    layout
        .with_kind(id, |kind| element::<TextElement>(kind).is_some())
        .unwrap_or(false)
}

/// The text of `child`, where what is around it adds nothing to see and takes no room.
fn text_in(layout: &Layout<'_>, child: ElementId) -> Option<Inner> {
    let mut id = child;
    let mut controls = Vec::new();

    loop {
        let (data, control, inside) = layout.with_kind(id, |kind| {
            let goes_on = kind.flows_in_text() || kind.flattened_by_layouts();

            (
                element::<TextElement>(kind).map(|text| text.data.clone()),
                element::<ControlElement>(kind).is_some(),
                goes_on.then(|| kind.wrapped_child(layout, id)).flatten(),
            )
        })?;

        if let Some(data) = data {
            return Some(Inner { id, data, controls });
        }

        if control {
            controls.push(id);
        }

        id = inside?;
    }
}

/// Where glyphs of a run are on one line, from the corner of the text.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    line: usize,
    rect: Rect,
}

/// Where the glyphs of each of the `count` runs are: a place for each stretch of them on a line, as
/// high as a line of text of their size, also where something else makes the line higher.
fn places_of(
    text: &TextLayout,
    count: usize,
    width: f32,
    alignment: TextAlignment,
) -> Vec<Vec<Place>> {
    let mut places: Vec<Vec<Place>> = vec![Vec::new(); count];

    for (index, line) in text.lines().iter().enumerate() {
        let left = text.line_offset(index, width, alignment);
        let bounds = line.bounds;
        // The spaces that hang at the end of a line are not part of it.
        let visible = line
            .glyphs
            .iter()
            .rposition(|glyph| !glyph.is_space)
            .map_or(0, |last| last + 1);
        let mut open = None;

        for glyph in &line.glyphs[..visible] {
            let run = (glyph.run as usize).checked_sub(1);

            if let Some(places) = run.and_then(|run| places.get_mut(run)) {
                let scale = glyph.size / text.font_size();
                // Lines of a set height are not higher for a larger run.
                let height = (text.line_height() * scale).min(bounds.text_height);
                let above = (text.ascent() * scale).min(bounds.ascent - bounds.text_top);
                let rect = Rect::new(
                    left + glyph.x,
                    bounds.top + bounds.ascent - above,
                    glyph.advance.max(0.0),
                    height,
                );

                match places.last_mut() {
                    Some(last) if open == run => last.rect = last.rect.union(rect),
                    _ => places.push(Place { line: index, rect }),
                }
            }

            open = run;
        }
    }

    places
}

/// The places of runs that follow each other, where those that touch on a line are one.
fn joined(places: &[Vec<Place>]) -> Vec<Rect> {
    /// How far apart places are that still touch, in points: what rounding makes of nothing.
    const TOUCHING: f32 = 0.01;

    let mut joined: Vec<Place> = Vec::new();

    for place in places.iter().flatten() {
        let touched = joined.iter_mut().find(|other| {
            other.line == place.line
                && (place.rect.x - other.rect.max_x())
                    .abs()
                    .min((other.rect.x - place.rect.max_x()).abs())
                    < TOUCHING
        });

        match touched {
            Some(other) => other.rect = other.rect.union(place.rect),
            None => joined.push(*place),
        }
    }

    joined.into_iter().map(|place| place.rect).collect()
}

/// What a screen reader says for the view `id`, with what is in it.
fn name_of(layout: &Layout<'_>, id: ElementId) -> String {
    let (own, goes_on) = layout
        .with_kind(id, |kind| {
            let mut info = crate::accessibility::AccessibilityInfo::default();
            let spec = kind.accessibility_spec();

            if kind.is_hidden() || spec.is_some_and(|spec| spec.hidden == Some(true)) {
                return (String::new(), false);
            }

            if let Some(label) = spec
                .and_then(|spec| spec.label.as_ref())
                .and_then(|label| label.static_value())
            {
                return (label.clone(), false);
            }

            kind.accessibility(&mut info);

            let goes_on = !info.hidden && info.label.is_empty();

            (info.label, goes_on)
        })
        .unwrap_or_default();

    if !goes_on {
        return own;
    }

    let names: Vec<String> = layout
        .layout_children(id)
        .into_iter()
        .map(|child| name_of(layout, child))
        .filter(|name| !name.is_empty())
        .collect();

    names.join(" ")
}
