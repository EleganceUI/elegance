//! Text in runs: stretches of one text that have a font, a colour, a background or lines of their
//! own, laid out and wrapped as one text.

use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::events::target::EventBinding;
use crate::events::{EventHandler, EventResult, PointerEvent, PointerKind, contains};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::styles::theme::ForegroundKey;
use crate::text::font::{Font, FontKey, Fonts, FontsKey};
use crate::text::run_style::TextRun;
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::Color;
use elg_platform::PointerButton;
use elg_reactive::untrack;
use elg_render::display::{GlyphRun, RunLook, TextLook, run_backgrounds, run_lines};
use elg_text::{FieldKind, LayoutOptions, StyledRun, TextAlignment, TextLayout};
use std::cell::RefCell;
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

/// What a styled text is, and what it was last laid out as: shared by its element, which draws
/// it, and its handler, which hears the taps from where the dispatcher calls it.
struct StyledData {
    runs: Vec<TextRun>,
    /// The text of every run, one after the other.
    text: String,
    /// Where each run is in `text`.
    ranges: Vec<Range<usize>>,
    font: Font,
    color: Color,
    fonts: Option<Fonts>,
    /// The layout in the width and font library epoch it was last made for.
    laid: Option<(Option<u32>, u64, Rc<TextLayout>)>,
    /// The run a tap began on.
    pressed: Option<usize>,
}

impl StyledData {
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
            pressed: None,
        }
    }

    /// The text laid out in `width`. None when no font is registered for it.
    fn layout(&mut self, width: Option<f32>) -> Option<Rc<TextLayout>> {
        let fonts = self.fonts.as_ref()?;
        let epoch = fonts.library().epoch();
        let key = width.filter(|width| width.is_finite()).map(f32::to_bits);

        if let Some((laid_for, laid_epoch, layout)) = &self.laid
            && *laid_for == key
            && *laid_epoch == epoch
        {
            return Some(layout.clone());
        }

        let base = fonts.resolve(&self.font)?;
        let runs: Vec<StyledRun> = self
            .runs
            .iter()
            .zip(&self.ranges)
            .map(|(run, range)| StyledRun {
                range: range.clone(),
                font: fonts.resolve(&run.style.font(&self.font)).unwrap_or(base),
                keep_together: run.style.keeps_together(),
                placeholder: run.attachment.is_some().then_some(run.attachment_size),
            })
            .collect();
        let mut options = LayoutOptions::new(base, self.font.size());

        options.max_width = key.map(f32::from_bits);

        let layout = Rc::new(fonts.library().layout_runs(&self.text, &runs, &options)?);

        self.laid = Some((key, epoch, layout.clone()));

        Some(layout)
    }
}

/// The element of a styled text.
struct StyledElement {
    data: Rc<RefCell<StyledData>>,
    binding: EventBinding,
    /// The views that stand in the place of runs, by the run, as they were made.
    attachments: Vec<(usize, ElementId)>,
    /// Those of them that have a place in the text as it is laid out now.
    shown: Vec<ElementId>,
}

/// The handler of the taps on the runs of a styled text.
struct Tapper {
    data: Rc<RefCell<StyledData>>,
}

impl Tapper {
    /// The run with a tap that is at `location` (in the window), when the text is in `frame`.
    fn run_at(&self, location: Point, frame: Rect) -> Option<usize> {
        let mut data = self.data.borrow_mut();
        let layout = data.layout(Some(frame.width))?;
        let local = Point::new(location.x - frame.x, location.y - frame.y);
        let glyph = layout.glyph_at(local, frame.width, TextAlignment::Leading)?;
        let index = (glyph.run as usize).checked_sub(1)?;

        data.runs.get(index)?.on_tap.is_some().then_some(index)
    }
}

impl EventHandler for Tapper {
    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        match event.kind {
            PointerKind::Down if event.button == PointerButton::Left => {
                let run = self.run_at(event.location, frame);

                self.data.borrow_mut().pressed = run;

                // Taken only on a run that does something; a gesture around may take it over.
                EventResult {
                    consumed: run.is_some(),
                    redraw: false,
                    cancellable: true,
                }
            }
            PointerKind::Up => {
                let pressed = self.data.borrow_mut().pressed.take();
                let released = self.run_at(event.location, frame);
                let tap = pressed
                    .filter(|run| Some(*run) == released)
                    .and_then(|run| self.data.borrow().runs[run].on_tap.clone());

                // Called after the borrow ends: the action may change the text.
                if let Some(tap) = &tap {
                    tap();
                }

                if pressed.is_some() {
                    EventResult::consumed()
                } else {
                    EventResult::NONE
                }
            }
            PointerKind::Cancel => {
                self.data.borrow_mut().pressed = None;

                EventResult::NONE
            }
            _ => EventResult::NONE,
        }
    }
}

impl ElementKind for StyledElement {
    fn name(&self) -> &'static str {
        "StyledText"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        let data = self.data.borrow();

        out.detail = crate::accessibility::inspect::detail_of(&data.text);
        out.property("runs", data.runs.len().to_string());
    }

    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        let data = self.data.borrow();

        if data.text.is_empty() {
            info.hidden = true;

            return;
        }

        info.role = crate::accessibility::AccessRole::Label;
        info.label = data.text.clone();
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        self.data
            .borrow_mut()
            .layout(proposal.width)
            .map_or_else(Size::default, |layout| layout.size())
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let frame: Rect = layout.frame_of(id);
        let mut data = self.data.borrow_mut();
        let Some(text) = data.layout(Some(frame.width)) else {
            return;
        };
        let Some(fonts) = &data.fonts else {
            return;
        };
        let looks: Vec<RunLook> = data.runs.iter().map(|run| run.style.look()).collect();
        let look = TextLook {
            color: data.color,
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
            data.font.size(),
            &look,
            origin,
            frame.width,
            alignment,
            list.scale,
        ));

        // What stands in the place of text is drawn over it.
        drop(data);

        for child in self.shown.clone() {
            layout.paint(child, list);
        }
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        _id: ElementId,
        bounds: Rect,
        _proposal: ProposedSize,
    ) {
        self.shown.clear();

        let Some(text) = self.data.borrow_mut().layout(Some(bounds.width)) else {
            return;
        };

        for (run, child) in &self.attachments {
            let found = text.lines().iter().enumerate().find_map(|(line, laid)| {
                laid.glyphs
                    .iter()
                    .find(|glyph| glyph.placeholder && glyph.run as usize == run + 1)
                    .map(|glyph| (line, *glyph))
            });
            let Some((line, glyph)) = found else {
                continue;
            };

            // In the middle of the line, as wide as its room, which is a square.
            let side = glyph.advance;
            let at = Point::new(
                bounds.x + text.line_offset(line, bounds.width, TextAlignment::Leading) + glyph.x,
                bounds.y + line as f32 * text.line_height() + (text.line_height() - side) / 2.0,
            );
            let offer = ProposedSize {
                width: Some(side),
                height: Some(side),
            };

            layout.place(*child, at, offer);
            self.shown.push(*child);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        // What stands in the place of text is over it.
        for child in self.shown.iter().rev() {
            if layout.hit_test(*child, point, path) {
                return true;
            }
        }

        contains(layout.frame_of(id), point)
    }

    fn event_binding(&self) -> Option<EventBinding> {
        let taps = self
            .data
            .borrow()
            .runs
            .iter()
            .any(|run| run.on_tap.is_some());

        taps.then(|| self.binding.clone())
    }
}

// TODO(update): update in place (`ViewNode::update`): rebind the runs of styled text. Until then it is made again where
// its view changes.
impl ViewNode for StyledText {
    fn is_text(&self) -> bool {
        true
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let fonts = untrack(|| context.environment().get::<FontsKey>());
        let data = Rc::new(RefCell::new(StyledData::new(self.runs.clone(), fonts)));
        let handler: crate::events::target::HandlerRef =
            Rc::new(RefCell::new(Tapper { data: data.clone() }));
        let id = context.tree().insert(StyledElement {
            data,
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: true,
                environment: context.environment().clone(),
            },
            attachments: Vec::new(),
            shown: Vec::new(),
        });
        let mut attachments = Vec::new();

        for (run, own) in self.runs.iter().enumerate() {
            if let Some(view) = &own.attachment {
                let child = view.lower(context);

                context.tree().attach(id, child);
                attachments.push((run, child));
            }
        }

        context
            .tree()
            .with_kind_mut(id, |element: &mut StyledElement| {
                element.attachments = attachments;
            });

        let font =
            Prop::from_environment(|environment: &EnvironmentValues| environment.get::<FontKey>());

        context.bind(id, font, |element: &mut StyledElement, font| {
            let mut data = element.data.borrow_mut();

            if data.font == font {
                return Change::None;
            }

            data.font = font;
            data.laid = None;

            Change::Layout
        });

        let color = Prop::from_environment(|environment: &EnvironmentValues| {
            environment.get::<ForegroundKey>()
        });

        context.bind(id, color, |element: &mut StyledElement, color| {
            let mut data = element.data.borrow_mut();

            if data.color == color {
                Change::None
            } else {
                data.color = color;

                Change::Paint
            }
        });

        id
    }
}
