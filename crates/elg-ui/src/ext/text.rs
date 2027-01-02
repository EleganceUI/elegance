//! The modifiers of the text in a view.

use crate::environment::environment_ext::environment_value;
use crate::ext::{EnvironmentExt, ModifierFn};
use crate::text::font::{Font, FontKey, Weight};
use crate::text::typography::{
    FontFeaturesKey, ItalicKey, LineHeight, LineHeightKey, LineLimitKey, LineSpacingKey,
    StrikethroughKey, TextAlignmentKey, TextDecorationOptions, TextShadowKey, TextShadowOptions,
    TextStrokeKey, TrackingKey, TruncationModeKey, TruncationTooltipKey, UnderlineKey,
    text_stroke_prop,
};
use crate::{
    DynamicTypeScaleKey, FontFeature, ForegroundKey, ForegroundStyleKey, IntoProp, Prop,
    TextAlignment, TruncationMode,
};
use elg_paint::{Color, ShapeStyle, TextShadow};

/// The font, the color and the lines of the text of a view and of the views inside it.
#[crate::modifier_family(add_text)]
pub trait TextExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_text(self, modifier: impl ModifierFn) -> Out;

    // The font and its color.

    /// The font of the text inside, unless it is given another.
    fn font(self, font: impl IntoProp<Font>) -> Out {
        self.add_text(environment_value::<FontKey>(font))
    }

    /// The weight of the font inside, which keeps its size and family.
    fn font_weight(self, weight: impl IntoProp<Weight>) -> Out {
        let weight: Prop<Weight> = weight.into_prop();

        self.add_text(environment_value::<FontKey>(Prop::from_environment(
            move |environment| environment.get::<FontKey>().weight(weight.get(environment)),
        )))
    }

    /// The fill style (colour, gradient, or backdrop) of the text and shapes inside that have
    /// none of their own.
    fn foreground_style(self, style: impl IntoProp<ShapeStyle>) -> Out {
        let style: Prop<ShapeStyle> = style.into_prop();

        if let Some(&ShapeStyle::Color(color)) = style.static_value() {
            return self.add_text(move |content| {
                content
                    .environment::<ForegroundStyleKey>(None)
                    .environment::<ForegroundKey>(color)
            });
        }

        let for_color = style.clone();
        let fallback =
            Prop::from_environment(move |environment| match for_color.get(environment) {
                ShapeStyle::Color(c) => c,
                ShapeStyle::Linear(g) => g.stops.0.first().map_or(Color::WHITE, |s| s.color),
                ShapeStyle::Radial(g) => g.stops.0.first().map_or(Color::WHITE, |s| s.color),
                ShapeStyle::Elliptical(g) => g.stops.0.first().map_or(Color::WHITE, |s| s.color),
                ShapeStyle::Angular(g) => g.stops.0.first().map_or(Color::WHITE, |s| s.color),
                ShapeStyle::Backdrop(b) => b.tint,
            });
        let for_style = Prop::from_environment(move |environment| Some(style.get(environment)));

        self.add_text(move |content| {
            content
                .environment::<ForegroundKey>(fallback)
                .environment::<ForegroundStyleKey>(for_style)
        })
    }

    /// Sets whether the font inside is slanted (italic), keeping its family, size, and weight.
    fn italic(self, italic: impl IntoProp<bool>) -> Out {
        let italic: Prop<bool> = italic.into_prop();

        self.add_text(environment_value::<ItalicKey>(Prop::from_environment(
            move |environment| Some(italic.get(environment)),
        )))
    }

    /// Uses tabular (equal-width) figures (`tnum = 1`) for text inside.
    fn monospaced_digits(self) -> Out {
        self.font_feature(FontFeature::TABULAR_FIGURES)
    }

    /// Enables or configures an OpenType feature on text inside.
    fn font_feature(self, feature: impl IntoProp<FontFeature>) -> Out {
        let feature: Prop<FontFeature> = feature.into_prop();

        self.add_text(environment_value::<FontFeaturesKey>(
            Prop::from_environment(move |environment| {
                let mut features = environment.get::<FontFeaturesKey>();
                let next = feature.get(environment);
                if let Some(existing) = features.iter_mut().find(|f| f.tag == next.tag) {
                    existing.value = next.value;
                } else {
                    features.push(next);
                }
                features
            }),
        ))
    }

    /// Configures multiple OpenType features on text inside.
    fn font_features(self, features: impl IntoProp<Vec<FontFeature>>) -> Out {
        let features: Prop<Vec<FontFeature>> = features.into_prop();

        self.add_text(environment_value::<FontFeaturesKey>(
            Prop::from_environment(move |environment| {
                let mut combined = environment.get::<FontFeaturesKey>();
                for next in features.get(environment) {
                    if let Some(existing) = combined.iter_mut().find(|f| f.tag == next.tag) {
                        existing.value = next.value;
                    } else {
                        combined.push(next);
                    }
                }
                combined
            }),
        ))
    }

    // Lines, spacing and strokes.

    /// Extra vertical space between consecutive lines, in points.
    fn line_spacing(self, spacing: impl IntoProp<f32>) -> Out {
        self.add_text(environment_value::<LineSpacingKey>(spacing))
    }

    /// Explicit line box height in points, vertically centered with symmetric half-leading.
    fn line_height(self, height: impl IntoProp<f32>) -> Out {
        let height = height.into_prop();

        self.add_text(environment_value::<LineHeightKey>(Prop::from_environment(
            move |environment| Some(LineHeight::Exact(height.get(environment))),
        )))
    }

    /// Multiplier applied to the font's natural line height, with symmetric half-leading.
    fn line_height_multiple(self, multiple: impl IntoProp<f32>) -> Out {
        let multiple = multiple.into_prop();

        self.add_text(environment_value::<LineHeightKey>(Prop::from_environment(
            move |environment| Some(LineHeight::Multiple(multiple.get(environment))),
        )))
    }

    /// Extra horizontal space between character clusters, in points. Positive widens, negative
    /// tightens.
    fn tracking(self, tracking: impl IntoProp<f32>) -> Out {
        self.add_text(environment_value::<TrackingKey>(tracking))
    }

    /// Where an ellipsis is placed when text exceeds its line limit or maximum height.
    fn truncation_mode(self, mode: impl IntoProp<TruncationMode>) -> Out {
        self.add_text(environment_value::<TruncationModeKey>(mode))
    }

    /// Whether text that was cut with an ellipsis shows all of itself in a tooltip while the pointer rests on it. It
    /// does unless this says otherwise, and leaves it to the tooltip of a view around it where there is one.
    fn truncation_tooltip(self, shows: impl IntoProp<bool>) -> Out {
        self.add_text(environment_value::<TruncationTooltipKey>(shows))
    }

    /// Maximum number of lines to show (`0` means no limit).
    fn line_limit(self, lines: impl IntoProp<usize>) -> Out {
        self.add_text(environment_value::<LineLimitKey>(lines))
    }

    /// Horizontal alignment of lines within multi-line text.
    fn multiline_text_alignment(self, alignment: impl IntoProp<TextAlignment>) -> Out {
        self.add_text(environment_value::<TextAlignmentKey>(alignment))
    }

    /// Draws an underline beneath text while `underline` is true.
    fn underline(self, underline: impl IntoProp<bool>) -> Out {
        self.underline_with(underline, |options| options)
    }

    /// The same, in a color and a style of its own.
    ///
    /// ```ignore
    /// Text("teh").underline(true, color: .danger, style: StrokeStyle::dotted(1.5, 1.5))
    /// ```
    fn underline_with(
        self,
        underline: impl IntoProp<bool>,
        options: impl FnOnce(TextDecorationOptions) -> TextDecorationOptions,
    ) -> Out {
        let line = options(TextDecorationOptions::default()).line(underline);

        self.add_text(environment_value::<UnderlineKey>(line))
    }

    /// Draws a strikethrough line across text while `strikethrough` is true.
    fn strikethrough(self, strikethrough: impl IntoProp<bool>) -> Out {
        self.strikethrough_with(strikethrough, |options| options)
    }

    /// The same, in a color and a style of its own.
    fn strikethrough_with(
        self,
        strikethrough: impl IntoProp<bool>,
        options: impl FnOnce(TextDecorationOptions) -> TextDecorationOptions,
    ) -> Out {
        let line = options(TextDecorationOptions::default()).line(strikethrough);

        self.add_text(environment_value::<StrikethroughKey>(line))
    }

    /// Scales font sizes of `Text` and `TextField` views in this subtree by `scale` (defaults to `1.0`).
    fn dynamic_type_scale(self, scale: impl IntoProp<f32>) -> Out {
        self.add_text(environment_value::<DynamicTypeScaleKey>(scale))
    }

    /// Alias for [`dynamic_type_scale`](Self::dynamic_type_scale).
    fn text_scale(self, scale: impl IntoProp<f32>) -> Out {
        self.dynamic_type_scale(scale)
    }

    /// Draws a shadow behind text glyphs.
    fn text_shadow(self, shadow: impl IntoProp<TextShadow>) -> Out {
        let shadow = shadow.into_prop();

        self.add_text(environment_value::<TextShadowKey>(
            match shadow.static_value() {
                Some(&value) => Prop::Value(Some(value)),
                None => Prop::from_environment(move |environment| Some(shadow.get(environment))),
            },
        ))
    }

    /// Draws a shadow behind text glyphs configured from [`TextShadowOptions`].
    fn text_shadow_with(self, options: impl FnOnce(TextShadowOptions) -> TextShadowOptions) -> Out {
        self.text_shadow(options(TextShadowOptions::default()).shadow)
    }

    /// Draws an outline of `color` and `width` points around text glyphs.
    fn text_stroke(self, color: impl IntoProp<Color>, width: impl IntoProp<f32>) -> Out {
        let stroke = text_stroke_prop(color, width);

        self.add_text(environment_value::<TextStrokeKey>(
            match stroke.static_value() {
                Some(&value) => Prop::Value(Some(value)),
                None => Prop::from_environment(move |environment| Some(stroke.get(environment))),
            },
        ))
    }

    /// Alias for [`text_stroke`](Self::text_stroke).
    fn text_outline(self, color: impl IntoProp<Color>, width: impl IntoProp<f32>) -> Out {
        self.text_stroke(color, width)
    }
}
