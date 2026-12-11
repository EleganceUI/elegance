//! Text in runs: stretches of one text that have a font, a colour, a background or lines of their
//! own, laid out and wrapped as one text.

use crate::environment::EnvironmentValues;
use crate::events::contains;
use crate::font::{Font, FontKey, Fonts, FontsKey};
use crate::layout::Layout;
use crate::paint::DisplayList;
use crate::prop::Prop;
use crate::run_style::TextRun;
use crate::theme::ForegroundKey;
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::Color;
use elg_reactive::untrack;
use elg_render::display::{GlyphRun, RunLook, TextLook, run_backgrounds, run_lines};
use elg_text::{FieldKind, LayoutOptions, StyledRun, TextAlignment, TextLayout};
use std::ops::Range;
use std::rc::Rc;

/// Runs of text, each with a style of its own, in the font and the foreground colour of the
/// environment unless the style says otherwise. A new line in a run starts a paragraph, and lines
/// wrap across runs as in one text.
#[derive(Clone)]
pub struct StyledText {
    runs: Vec<TextRun>,
}

impl StyledText {
    pub fn new<R: Into<TextRun>>(runs: impl IntoIterator<Item = R>) -> Self {
        Self {
            runs: runs.into_iter().map(Into::into).collect(),
        }
    }
}

impl IntoView for StyledText {
    fn into_view(self) -> View {
        View::new(self)
    }
}

/// What a styled text is, and what it was last laid out as.
struct StyledElement {
    runs: Vec<TextRun>,
    /// The text of every run, one after the other.
    text: String,
    /// Where each run is in `text`.
    ranges: Vec<Range<usize>>,
    font: Font,
    color: Color,
    fonts: Option<Fonts>,
    /// The layout in the width it was last made for: the bits of the width, none for no limit.
    laid: Option<(Option<u32>, Rc<TextLayout>)>,
}

impl StyledElement {
    fn new(runs: Vec<TextRun>, fonts: Option<Fonts>) -> Self {
        let mut text = String::new();
        let mut ranges = Vec::new();

        for run in &runs {
            let start = text.len();

            text.push_str(&run.text);
            ranges.push(start..text.len());
        }

        Self {
            runs,
            text,
            ranges,
            font: Font::default(),
            color: Color::BLACK,
            fonts,
            laid: None,
        }
    }

    /// The text laid out in `width`. None when no font is registered for it.
    fn layout(&mut self, width: Option<f32>) -> Option<Rc<TextLayout>> {
        let key = width.filter(|width| width.is_finite()).map(f32::to_bits);

        if let Some((laid_for, layout)) = &self.laid
            && *laid_for == key
        {
            return Some(layout.clone());
        }

        let fonts = self.fonts.as_ref()?;
        let base = fonts.resolve(&self.font)?;
        let runs: Vec<StyledRun> = self
            .runs
            .iter()
            .zip(&self.ranges)
            .map(|(run, range)| StyledRun {
                range: range.clone(),
                font: fonts.resolve(&run.style.font(&self.font)).unwrap_or(base),
                keep_together: run.style.keeps_together(),
                placeholder: None,
            })
            .collect();
        let mut options = LayoutOptions::new(base, self.font.size());

        options.max_width = key.map(f32::from_bits);

        let layout = Rc::new(fonts.library().layout_runs(&self.text, &runs, &options)?);

        self.laid = Some((key, layout.clone()));

        Some(layout)
    }
}

impl ElementKind for StyledElement {
    fn name(&self) -> &'static str {
        "StyledText"
    }

    fn inspect(&self, out: &mut crate::inspect::Inspection) {
        out.detail = crate::inspect::detail_of(&self.text);
        out.property("runs", self.runs.len().to_string());
    }

    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        if self.text.is_empty() {
            info.hidden = true;

            return;
        }

        info.role = crate::accessibility::AccessRole::Label;
        info.label = self.text.clone();
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        self.layout(proposal.width)
            .map_or_else(Size::default, |layout| layout.size())
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let frame: Rect = layout.frame_of(id);
        let Some(text) = self.layout(Some(frame.width)) else {
            return;
        };
        let Some(fonts) = &self.fonts else {
            return;
        };
        let looks: Vec<RunLook> = self.runs.iter().map(|run| run.style.look()).collect();
        let look = TextLook {
            color: self.color,
            runs: &looks,
        };
        let origin = Point::new(frame.x, frame.y);
        let alignment = TextAlignment::Leading;

        // Backgrounds under the lines, and both under the glyphs.
        list.commands.extend(run_backgrounds(
            &text,
            &look,
            origin,
            frame.width,
            alignment,
        ));
        list.commands.extend(run_lines(
            &text,
            &look,
            origin,
            frame.width,
            alignment,
            list.scale,
        ));
        list.commands.extend(GlyphRun::from_layout_with(
            fonts.library(),
            &text,
            FieldKind::Multi,
            self.font.size(),
            &look,
            origin,
            frame.width,
            alignment,
            list.scale,
        ));
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        _path: &mut Vec<ElementId>,
    ) -> bool {
        contains(layout.frame_of(id), point)
    }
}

impl ViewNode for StyledText {
    fn is_text(&self) -> bool {
        true
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let fonts = untrack(|| context.environment().get::<FontsKey>());
        let id = context
            .tree()
            .insert(StyledElement::new(self.runs.clone(), fonts));

        let font =
            Prop::from_environment(|environment: &EnvironmentValues| environment.get::<FontKey>());

        context.bind(id, font, |element: &mut StyledElement, font| {
            if element.font == font {
                return Change::None;
            }

            element.font = font;
            element.laid = None;

            Change::Layout
        });

        let color = Prop::from_environment(|environment: &EnvironmentValues| {
            environment.get::<ForegroundKey>()
        });

        context.bind(id, color, |element: &mut StyledElement, color| {
            if element.color == color {
                Change::None
            } else {
                element.color = color;

                Change::Paint
            }
        });

        id
    }
}
