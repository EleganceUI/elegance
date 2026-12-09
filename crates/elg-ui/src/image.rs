//! Images: an icon of an icon set, which is a glyph of the font of the set, and the label that has
//! one.

use crate::effects::EffectsExt;
use crate::font::{Font, FontKey};
use crate::icons::resolve;
use crate::prop::{IntoProp, Prop};
use crate::stacks::{HStack, ZStack};
use crate::text::{Text, TextAlignment};
use crate::theme::ForegroundKey;
use crate::view::{IntoView, View};
use elg_core::throw_usage;

/// An icon, by the name it has in its set: `phosphor.heart`, or `heart` in the default set, with a
/// variant at the end: `heart.fill`. It is a glyph, so it takes the size and weight of the font
/// around it, and the foreground colour, and sits on the baseline of the text next to it.
pub struct Image {
    family: String,
    layers: Vec<(String, f32)>,
}

impl Image {
    /// The icon of the name.
    ///
    /// Panics with a usage error when there is no such icon or set; the message has the names
    /// that are nearest to it.
    pub fn system(name: &str) -> Self {
        match resolve(name) {
            Ok(icon) => Self {
                family: icon.family,
                layers: icon.layers,
            },
            Err(error) => throw_usage(error.to_string()),
        }
    }

    /// A layer of the icon: one glyph, in its font, in the size and weight of the environment.
    fn layer(&self, glyph: &str, opacity: f32) -> View {
        let family = self.family.clone();
        let glyph = Text::new(glyph.to_owned())
            .font(Prop::from_environment(move |environment| {
                let font = environment.get::<FontKey>();

                Font::custom(family.clone(), font.size(), font.font_weight())
            }))
            .foreground_style(Prop::from_environment(|environment| {
                environment.get::<ForegroundKey>()
            }))
            .line_limit(1)
            .multiline_text_alignment(TextAlignment::Center)
            .into_view();

        if opacity < 1.0 {
            glyph.opacity(opacity)
        } else {
            glyph
        }
    }
}

impl IntoView for Image {
    fn into_view(self) -> View {
        // A two-tone icon is its layers on each other, each at its own opacity.
        match self.layers.as_slice() {
            [(glyph, opacity)] => self.layer(glyph, *opacity),
            layers => ZStack::new()
                .children(
                    layers
                        .iter()
                        .map(|(glyph, opacity)| self.layer(glyph, *opacity)),
                )
                .into_view(),
        }
    }
}

/// A title with an icon in front of it.
pub struct Label {
    title: crate::prop::Prop<String>,
    icon: Image,
}

impl Label {
    pub fn new(title: impl IntoProp<String>, icon: Image) -> Self {
        Self {
            title: title.into_prop(),
            icon,
        }
    }
}

impl IntoView for Label {
    fn into_view(self) -> View {
        HStack::new()
            .spacing(6.0)
            .child(self.icon)
            .child(Text::new(self.title))
            .into_view()
    }
}
