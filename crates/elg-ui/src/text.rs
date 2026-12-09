//! The text view: a string in a font and a colour, laid out in the room it is given.

use crate::environment::EnvironmentValues;
use crate::font::{Font, FontKey, Fonts, FontsKey, Weight};
use crate::layout::Layout;
use crate::paint::DisplayList;
use crate::prop::{IntoProp, Prop};
use crate::theme::ForegroundKey;
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_display::{Command, GlyphRun};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::Color;
use elg_reactive::untrack;
use elg_text::{FieldKind, FontId, LayoutOptions, TextLayout};

pub use elg_text::TextAlignment;

/// A run of text in the font and the foreground colour of its environment, unless it is given
/// others.
#[derive(Clone)]
pub struct Text {
    content: Prop<String>,
    font: Option<Prop<Font>>,
    weight: Option<Prop<Weight>>,
    foreground: Option<Prop<Color>>,
    line_limit: usize,
    alignment: TextAlignment,
}

impl Text {
    pub fn new(content: impl IntoProp<String>) -> Self {
        Self {
            content: content.into_prop(),
            font: None,
            weight: None,
            foreground: None,
            line_limit: 0,
            alignment: TextAlignment::Leading,
        }
    }

    /// The font of this text, whatever the environment says.
    pub fn font(mut self, font: impl IntoProp<Font>) -> Self {
        self.font = Some(font.into_prop());

        self
    }

    /// The weight of the font of this text, which keeps its size and family.
    pub fn font_weight(mut self, weight: impl IntoProp<Weight>) -> Self {
        self.weight = Some(weight.into_prop());

        self
    }

    pub fn bold(self) -> Self {
        self.font_weight(Weight::Bold)
    }

    /// The colour of this text, whatever the environment says.
    pub fn foreground_style(mut self, color: impl IntoProp<Color>) -> Self {
        self.foreground = Some(color.into_prop());

        self
    }

    /// At most this many lines, the last ending in an ellipsis when there is more. 0 is no limit.
    pub fn line_limit(mut self, lines: usize) -> Self {
        self.line_limit = lines;

        self
    }

    /// Where the lines are in the room of the text, when it has several.
    pub fn multiline_text_alignment(mut self, alignment: TextAlignment) -> Self {
        self.alignment = alignment;

        self
    }
}

impl IntoView for Text {
    fn into_view(self) -> View {
        View::new(self)
    }
}

struct TextElement {
    content: String,
    font: Font,
    color: Color,
    fonts: Option<Fonts>,
    line_limit: usize,
    alignment: TextAlignment,
}

impl TextElement {
    /// The text laid out in `width`, and the face that draws it. None when no font is registered
    /// for it.
    fn laid_out(&self, width: Option<f32>) -> Option<(TextLayout, FontId)> {
        let fonts = self.fonts.as_ref()?;
        let font = fonts.resolve(&self.font)?;
        let mut options = LayoutOptions::new(font, self.font.size());

        options.max_width = width.filter(|width| width.is_finite());
        options.line_limit = (self.line_limit > 0).then_some(self.line_limit);

        fonts
            .library()
            .layout(&self.content, &options)
            .map(|layout| (layout, font))
    }
}

impl ElementKind for TextElement {
    fn name(&self) -> &'static str {
        "Text"
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        self.laid_out(proposal.width)
            .map_or_else(Size::default, |(layout, _)| layout.size())
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let frame: Rect = layout.frame_of(id);

        let (Some(fonts), Some((text, font))) = (&self.fonts, self.laid_out(Some(frame.width)))
        else {
            return;
        };

        let run = GlyphRun::from_layout(
            fonts.library(),
            &text,
            font,
            FieldKind::Multi,
            self.font.size(),
            self.color,
            Point::new(frame.x, frame.y),
            frame.width,
            self.alignment,
            list.scale,
        );

        if !run.glyphs.is_empty() {
            list.commands.push(Command::Glyphs(run));
        }
    }
}

/// What a change of text makes: its size may be different.
fn relayout<T: PartialEq>(slot: &mut T, value: T) -> Change {
    if *slot == value {
        Change::None
    } else {
        *slot = value;

        Change::Layout
    }
}

impl ViewNode for Text {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let fonts = untrack(|| context.environment().get::<FontsKey>());
        let id = context.tree().insert(TextElement {
            content: String::new(),
            font: Font::default(),
            color: Color::BLACK,
            fonts,
            line_limit: self.line_limit,
            alignment: self.alignment,
        });

        context.bind(
            id,
            self.content.clone(),
            |text: &mut TextElement, content| relayout(&mut text.content, content),
        );

        let (own_font, weight) = (self.font.clone(), self.weight.clone());
        let font = Prop::from_environment(move |environment: &EnvironmentValues| {
            let mut font = match &own_font {
                Some(font) => font.get(environment),
                None => environment.get::<FontKey>(),
            };

            if let Some(weight) = &weight {
                font = font.weight(weight.get(environment));
            }

            font
        });

        context.bind(id, font, |text: &mut TextElement, font| {
            relayout(&mut text.font, font)
        });

        let own_color = self.foreground.clone();
        let color =
            Prop::from_environment(move |environment: &EnvironmentValues| match &own_color {
                Some(color) => color.get(environment),
                None => environment.get::<ForegroundKey>(),
            });

        context.bind(id, color, |text: &mut TextElement, color| {
            if text.color == color {
                Change::None
            } else {
                text.color = color;

                Change::Paint
            }
        });

        id
    }
}
