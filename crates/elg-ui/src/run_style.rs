//! How a run of text differs from the text around it, and the runs a text is made of.

use crate::font::{Font, Weight};
use elg_paint::Color;
use elg_render::display::RunLook;
use std::rc::Rc;

/// How a run of text differs from the text around it. What is not set is the text's own.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunStyle {
    pub weight: Option<Weight>,
    /// Slanted. Only where the family has a face that is: nothing is slanted by force.
    pub italic: bool,
    /// The family; empty is the text's own.
    pub family: String,
    pub color: Option<Color>,
    /// A rounded highlight behind the run.
    pub background: Option<Color>,
    pub underline: bool,
    pub strikethrough: bool,
    /// No line breaks inside the run. A run with a background is kept together too.
    pub keep_together: bool,
}

impl RunStyle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn weight(mut self, weight: impl Into<Weight>) -> Self {
        self.weight = Some(weight.into());

        self
    }

    pub fn italic(mut self, italic: bool) -> Self {
        self.italic = italic;

        self
    }

    pub fn family(mut self, family: impl Into<String>) -> Self {
        self.family = family.into();

        self
    }

    pub fn color(mut self, color: impl Into<Color>) -> Self {
        self.color = Some(color.into());

        self
    }

    pub fn background(mut self, color: impl Into<Color>) -> Self {
        self.background = Some(color.into());

        self
    }

    pub fn underline(mut self, underline: bool) -> Self {
        self.underline = underline;

        self
    }

    pub fn strikethrough(mut self, strikethrough: bool) -> Self {
        self.strikethrough = strikethrough;

        self
    }

    pub fn keep_together(mut self, keep: bool) -> Self {
        self.keep_together = keep;

        self
    }

    /// The font of the run when the text's is `base`: the family if there is one, at the size and
    /// weight of the text, then the weight, then the slant.
    pub(crate) fn font(&self, base: &Font) -> Font {
        let mut font = if self.family.is_empty() {
            base.clone()
        } else {
            Font::custom(self.family.clone(), base.size(), base.font_weight())
        };

        if let Some(weight) = self.weight {
            font = font.weight(weight);
        }

        if self.italic {
            font = font.italic(true);
        }

        font
    }

    pub(crate) fn keeps_together(&self) -> bool {
        self.keep_together || self.background.is_some()
    }

    pub(crate) fn look(&self) -> RunLook {
        RunLook {
            color: self.color,
            background: self.background,
            underline: self.underline,
            strikethrough: self.strikethrough,
        }
    }
}

/// A stretch of a text with a style of its own.
#[derive(Clone, Default)]
pub struct TextRun {
    pub text: String,
    pub style: RunStyle,
    /// What a tap on the run does: the pointer pressed and let go on the run.
    pub(crate) on_tap: Option<Rc<dyn Fn()>>,
}

impl std::fmt::Debug for TextRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextRun")
            .field("text", &self.text)
            .field("style", &self.style)
            .field("on_tap", &self.on_tap.is_some())
            .finish()
    }
}

impl TextRun {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: RunStyle::default(),
            on_tap: None,
        }
    }

    pub fn style(mut self, style: RunStyle) -> Self {
        self.style = style;

        self
    }

    /// What a tap on the run does: the pointer is pressed on it with the left button and let go on
    /// it. A press on another run, or on none, and a release elsewhere, are not a tap.
    pub fn on_tap(mut self, action: impl FnMut() + 'static) -> Self {
        self.on_tap = Some(crate::callback::action(action));

        self
    }
}

impl<S: Into<String>> From<S> for TextRun {
    fn from(text: S) -> Self {
        Self::new(text)
    }
}
