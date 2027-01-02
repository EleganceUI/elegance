//! Typography environment keys, view modifiers, and the layouts that a `Text` keeps.

use crate::environment::prop::{IntoProp, Number, Prop};
use crate::environment::system::{DynamicTypeScaleKey, LayoutDirectionKey, sanitize_text_scale};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::text::font::{Font, Weight};
use elg_geometry::{LayoutDirection, StrokeStyle};
use elg_paint::{Color, TextDecoration, TextShadow, TextStroke};
use elg_text::{
    FontFeature, FontId, LayoutOptions, StyledRun, TextAlignment, TextDirection, TextLayout,
    TruncationMode,
};
use std::cell::RefCell;
use std::rc::Rc;

/// How the line box height of text is determined when overridden from the font's natural metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineHeight {
    /// Explicit line box height in points, with symmetric half-leading.
    Exact(f32),
    /// Multiplier applied to the font's natural line height, with symmetric half-leading.
    Multiple(f32),
}

/// Extra vertical space between consecutive lines of text, in points.
pub struct LineSpacingKey;

impl EnvironmentKey for LineSpacingKey {
    type Value = f32;

    const NAME: &'static str = "elg.line_spacing";

    fn default_value(_: &EnvironmentValues) -> f32 {
        0.0
    }
}

/// Explicit line height override for text below.
pub struct LineHeightKey;

impl EnvironmentKey for LineHeightKey {
    type Value = Option<LineHeight>;

    const NAME: &'static str = "elg.line_height";

    fn default_value(_: &EnvironmentValues) -> Option<LineHeight> {
        None
    }
}

/// Extra horizontal space between character clusters, in points.
pub struct TrackingKey;

impl EnvironmentKey for TrackingKey {
    type Value = f32;

    const NAME: &'static str = "elg.tracking";

    fn default_value(_: &EnvironmentValues) -> f32 {
        0.0
    }
}

/// Where text is truncated when it exceeds its line limit or maximum height.
pub struct TruncationModeKey;

impl EnvironmentKey for TruncationModeKey {
    type Value = TruncationMode;

    const NAME: &'static str = "elg.truncation_mode";

    fn default_value(_: &EnvironmentValues) -> TruncationMode {
        TruncationMode::Tail
    }
}

/// Whether text that was cut with an ellipsis shows all of itself in a tooltip while the pointer rests on it.
pub struct TruncationTooltipKey;

impl EnvironmentKey for TruncationTooltipKey {
    type Value = bool;

    const NAME: &'static str = "elg.truncation_tooltip";

    fn default_value(_: &EnvironmentValues) -> bool {
        true
    }
}

/// Maximum number of lines shown by text views below (`0` means no limit).
pub struct LineLimitKey;

impl EnvironmentKey for LineLimitKey {
    type Value = usize;

    const NAME: &'static str = "elg.line_limit";

    fn default_value(_: &EnvironmentValues) -> usize {
        0
    }
}

/// Horizontal alignment of lines within multi-line text views below.
pub struct TextAlignmentKey;

impl EnvironmentKey for TextAlignmentKey {
    type Value = TextAlignment;

    const NAME: &'static str = "elg.text_alignment";

    fn default_value(_: &EnvironmentValues) -> TextAlignment {
        TextAlignment::Leading
    }
}

/// Whether text views below use an italic face (`None` leaves the font's own slant intact).
pub struct ItalicKey;

impl EnvironmentKey for ItalicKey {
    type Value = Option<bool>;

    const NAME: &'static str = "elg.italic";

    fn default_value(_: &EnvironmentValues) -> Option<bool> {
        None
    }
}

/// OpenType font features inherited by text views below, applied on top of `FontKey`'s features.
pub struct FontFeaturesKey;

impl EnvironmentKey for FontFeaturesKey {
    type Value = Vec<FontFeature>;

    const NAME: &'static str = "elg.font_features";

    fn default_value(_: &EnvironmentValues) -> Vec<FontFeature> {
        Vec::new()
    }
}

/// The line that text views below draw under their text, if they do.
pub struct UnderlineKey;

impl EnvironmentKey for UnderlineKey {
    type Value = Option<TextDecoration>;

    const NAME: &'static str = "elg.underline";

    fn default_value(_: &EnvironmentValues) -> Self::Value {
        None
    }
}

/// The line that text views below draw through their text, if they do.
pub struct StrikethroughKey;

impl EnvironmentKey for StrikethroughKey {
    type Value = Option<TextDecoration>;

    const NAME: &'static str = "elg.strikethrough";

    fn default_value(_: &EnvironmentValues) -> Self::Value {
        None
    }
}

/// Optional shadow drawn behind text views below.
pub struct TextShadowKey;

impl EnvironmentKey for TextShadowKey {
    type Value = Option<TextShadow>;

    const NAME: &'static str = "elg.text_shadow";

    fn default_value(_: &EnvironmentValues) -> Option<TextShadow> {
        None
    }
}

/// Optional outline drawn around text views below.
pub struct TextStrokeKey;

impl EnvironmentKey for TextStrokeKey {
    type Value = Option<TextStroke>;

    const NAME: &'static str = "elg.text_stroke";

    fn default_value(_: &EnvironmentValues) -> Option<TextStroke> {
        None
    }
}

/// A text shadow made by naming what differs from the default.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextShadowOptions {
    pub shadow: TextShadow,
}

#[crate::dot_helpers]
impl TextShadowOptions {
    pub fn color(mut self, color: impl Into<Color>) -> Self {
        self.shadow.color = color.into();

        self
    }

    /// The blur radius, in points.
    pub fn radius(mut self, radius: impl Number) -> Self {
        self.shadow.radius = radius.to_f32();

        self
    }

    pub fn x(mut self, x: impl Number) -> Self {
        self.shadow.x = x.to_f32();

        self
    }

    pub fn y(mut self, y: impl Number) -> Self {
        self.shadow.y = y.to_f32();

        self
    }
}

/// How a line under text or through it looks, as [`TextExt::underline_with`](crate::TextExt::underline_with) and
/// [`TextExt::strikethrough_with`](crate::TextExt::strikethrough_with) take it.
#[derive(Clone, Default)]
pub struct TextDecorationOptions {
    color: Option<Prop<Color>>,
    style: StrokeStyle,
}

#[crate::dot_helpers]
impl TextDecorationOptions {
    /// The color of the line; by default that of the text.
    pub fn color(mut self, color: impl IntoProp<Color>) -> Self {
        self.color = Some(color.into_prop());

        self
    }

    /// How thick the line is, and its dashes, dots or two lines: one solid line of a point by default.
    pub fn style(mut self, style: impl Into<StrokeStyle>) -> Self {
        self.style = style.into();

        self
    }

    /// The line, while `shows` is true.
    pub(crate) fn line(self, shows: impl IntoProp<bool>) -> Prop<Option<TextDecoration>> {
        let shows = shows.into_prop();
        let line = |color| TextDecoration {
            color,
            style: self.style.clone(),
        };

        if let (Some(&shows), None) = (shows.static_value(), &self.color) {
            return Prop::Value(shows.then(|| line(None)));
        }

        Prop::from_environment(move |environment| {
            shows.get(environment).then(|| TextDecoration {
                color: self.color.as_ref().map(|color| color.get(environment)),
                style: self.style.clone(),
            })
        })
    }
}

pub(crate) fn text_stroke_prop(
    color: impl IntoProp<Color>,
    width: impl IntoProp<f32>,
) -> Prop<TextStroke> {
    let color = color.into_prop();
    let width = width.into_prop();

    match (color.static_value(), width.static_value()) {
        (Some(&color), Some(&width)) => Prop::Value(TextStroke::new(color, width)),
        _ => Prop::from_environment(move |environment| {
            TextStroke::new(color.get(environment), width.get(environment))
        }),
    }
}

/// Resolved typography settings of a `Text`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextStyle {
    pub line_limit: usize,
    pub alignment: TextAlignment,
    pub line_spacing: f32,
    pub line_height: Option<LineHeight>,
    pub tracking: f32,
    pub truncation_mode: TruncationMode,
    pub underline: Option<TextDecoration>,
    pub strikethrough: Option<TextDecoration>,
    pub layout_direction: LayoutDirection,
    pub shadow: Option<TextShadow>,
    pub stroke: Option<TextStroke>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            line_limit: 0,
            alignment: TextAlignment::Leading,
            line_spacing: 0.0,
            line_height: None,
            tracking: 0.0,
            truncation_mode: TruncationMode::Tail,
            underline: None,
            strikethrough: None,
            layout_direction: LayoutDirection::LeftToRight,
            shadow: None,
            stroke: None,
        }
    }
}

impl TextStyle {
    /// Physical-LTR alignment resolved for `self.layout_direction` (`Leading` flips to right in
    /// RTL, `Trailing` flips to left).
    pub(crate) fn visual_alignment(&self) -> TextAlignment {
        self.alignment.resolved_in(self.layout_direction.is_rtl())
    }

    /// Applies these typography settings and `font`'s OpenType features onto `options`.
    pub(crate) fn apply(&self, font: &Font, options: &mut LayoutOptions) {
        options.line_limit = (self.line_limit > 0).then_some(self.line_limit);
        options.line_spacing = self.line_spacing;
        match self.line_height {
            Some(LineHeight::Exact(h)) => {
                options.line_height = Some(h);
                options.line_height_multiple = None;
            }
            Some(LineHeight::Multiple(m)) => {
                options.line_height = None;
                options.line_height_multiple = Some(m);
            }
            None => {
                options.line_height = None;
                options.line_height_multiple = None;
            }
        }
        options.tracking = self.tracking;
        options.truncation_mode = self.truncation_mode;
        options.features = font.font_features().to_vec();
        options.direction = if self.layout_direction.is_rtl() {
            TextDirection::RightToLeft
        } else {
            TextDirection::Auto
        };
    }

    /// Returns whether two styles produce different layouts (as opposed to paint-only differences
    /// like alignment, underline, or strikethrough).
    pub(crate) fn layout_differs(&self, other: &Self) -> bool {
        self.layout_key() != other.layout_key()
    }

    pub(crate) fn layout_key(&self) -> LayoutStyleKey {
        let line_height = match self.line_height {
            Some(LineHeight::Exact(v)) => (1, canonical_bits(v)),
            Some(LineHeight::Multiple(v)) => (2, canonical_bits(v)),
            None => (0, 0),
        };

        LayoutStyleKey {
            line_limit: self.line_limit,
            line_spacing: canonical_bits(self.line_spacing),
            line_height,
            tracking: canonical_bits(self.tracking),
            truncation_mode: self.truncation_mode,
            layout_direction: self.layout_direction,
        }
    }
}

/// Bit-exact key for layout-affecting typography fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LayoutStyleKey {
    line_limit: usize,
    line_spacing: u32,
    line_height: (u8, u32),
    tracking: u32,
    truncation_mode: TruncationMode,
    layout_direction: LayoutDirection,
}

fn canonical_bits(value: f32) -> u32 {
    if value.is_nan() {
        f32::NAN.to_bits()
    } else if value == 0.0 {
        0.0_f32.to_bits()
    } else {
        value.to_bits()
    }
}

/// Per-view typography overrides (falling back to environment keys when unset).
#[derive(Clone, PartialEq, Default)]
pub(crate) struct TextStyleOverrides {
    pub line_limit: Option<Prop<usize>>,
    pub alignment: Option<Prop<TextAlignment>>,
    pub line_spacing: Option<Prop<f32>>,
    pub line_height: Option<Prop<LineHeight>>,
    pub tracking: Option<Prop<f32>>,
    pub truncation_mode: Option<Prop<TruncationMode>>,
    pub underline: Option<Prop<Option<TextDecoration>>>,
    pub strikethrough: Option<Prop<Option<TextDecoration>>>,
    pub shadow: Option<Prop<TextShadow>>,
    pub stroke: Option<Prop<TextStroke>>,
}

impl TextStyleOverrides {
    pub(crate) fn resolve_prop(&self) -> Prop<TextStyle> {
        let own = self.clone();

        Prop::from_environment(move |environment: &EnvironmentValues| TextStyle {
            line_limit: match &own.line_limit {
                Some(p) => p.get(environment),
                None => environment.get::<LineLimitKey>(),
            },
            alignment: match &own.alignment {
                Some(p) => p.get(environment),
                None => environment.get::<TextAlignmentKey>(),
            },
            line_spacing: match &own.line_spacing {
                Some(p) => p.get(environment),
                None => environment.get::<LineSpacingKey>(),
            },
            line_height: match &own.line_height {
                Some(p) => Some(p.get(environment)),
                None => environment.get::<LineHeightKey>(),
            },
            tracking: match &own.tracking {
                Some(p) => p.get(environment),
                None => environment.get::<TrackingKey>(),
            },
            truncation_mode: match &own.truncation_mode {
                Some(p) => p.get(environment),
                None => environment.get::<TruncationModeKey>(),
            },
            underline: match &own.underline {
                Some(p) => p.get(environment),
                None => environment.get::<UnderlineKey>(),
            },
            strikethrough: match &own.strikethrough {
                Some(p) => p.get(environment),
                None => environment.get::<StrikethroughKey>(),
            },
            layout_direction: environment.get::<LayoutDirectionKey>(),
            shadow: match &own.shadow {
                Some(p) => Some(p.get(environment)),
                None => environment.get::<TextShadowKey>(),
            },
            stroke: match &own.stroke {
                Some(p) => Some(p.get(environment)),
                None => environment.get::<TextStrokeKey>(),
            },
        })
    }
}

/// Per-view font overrides (family/size, weight, slant, and OpenType features) resolved on top of
/// `FontKey`.
#[derive(Clone, PartialEq, Default)]
pub(crate) struct FontOverrides {
    pub font: Option<Prop<Font>>,
    pub family: Option<Prop<String>>,
    pub weight: Option<Prop<Weight>>,
    pub italic: Option<Prop<bool>>,
    pub features: Vec<Prop<Vec<FontFeature>>>,
}

impl FontOverrides {
    /// The font that a text with these is in, at the size that the person using the app has text scaled to.
    pub(crate) fn resolve_prop(&self) -> Prop<Font> {
        let own = self.clone();

        Prop::from_environment(move |environment: &EnvironmentValues| {
            scaled(own.resolve(environment), environment)
        })
    }

    /// The font that a text with these is in, before it is scaled: what the views in it are to inherit.
    pub(crate) fn resolve(&self, environment: &EnvironmentValues) -> Font {
        let mut font = match &self.font {
            Some(font) => font.get(environment),
            None => environment.get::<crate::text::font::FontKey>(),
        };

        if let Some(family) = &self.family {
            font = font.with_family(family.get(environment));
        }

        if let Some(weight) = &self.weight {
            font = font.weight(weight.get(environment));
        }

        if let Some(italic) = &self.italic {
            font = font.italic(italic.get(environment));
        } else if let Some(italic) = environment.get::<ItalicKey>() {
            font = font.italic(italic);
        }

        let env_features = environment.get::<FontFeaturesKey>();
        if !env_features.is_empty() {
            font = font.features(env_features);
        }

        for prop in &self.features {
            font = font.features(prop.get(environment));
        }

        font
    }

    /// What these change of the font of a text that they are of a part of.
    pub(crate) fn changes(&self, environment: &EnvironmentValues) -> FontChange {
        FontChange {
            font: self
                .font
                .as_ref()
                .map(|font| scaled(font.get(environment), environment)),
            family: self.family.as_ref().map(|family| family.get(environment)),
            weight: self.weight.as_ref().map(|weight| weight.get(environment)),
            italic: self.italic.as_ref().map(|italic| italic.get(environment)),
            features: self
                .features
                .iter()
                .flat_map(|features| features.get(environment))
                .collect(),
        }
    }
}

/// `font` at the size that text is scaled to in `environment`; icons are not text.
fn scaled(font: Font, environment: &EnvironmentValues) -> Font {
    if font.family().starts_with("elg.icons.") {
        return font;
    }

    let scale = sanitize_text_scale(environment.get::<DynamicTypeScaleKey>());

    if (scale - 1.0).abs() > f32::EPSILON {
        let size = font.size() * scale;

        font.with_size(size)
    } else {
        font
    }
}

/// How the font of a part of a text differs from that of the text.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct FontChange {
    font: Option<Font>,
    family: Option<String>,
    weight: Option<Weight>,
    italic: Option<bool>,
    features: Vec<FontFeature>,
}

impl FontChange {
    /// The font of the part, in a text whose font is `base`.
    pub(crate) fn on(&self, base: &Font) -> Font {
        let mut font = self.font.clone().unwrap_or_else(|| base.clone());

        if let Some(family) = &self.family {
            font = font.with_family(family.clone());
        }

        if let Some(weight) = self.weight {
            font = font.weight(weight);
        }

        if let Some(italic) = self.italic {
            font = font.italic(italic);
        }

        font.features(self.features.iter().copied())
    }

    /// Both, where `later` wins. A font takes the place of all that was said about it before.
    pub(crate) fn with(&self, later: &Self) -> Self {
        if later.font.is_some() {
            return later.clone();
        }

        Self {
            font: self.font.clone(),
            family: later.family.clone().or_else(|| self.family.clone()),
            weight: later.weight.or(self.weight),
            italic: later.italic.or(self.italic),
            features: self
                .features
                .iter()
                .chain(&later.features)
                .copied()
                .collect(),
        }
    }
}

/// How many layouts a text view keeps: the widths a parent probes in one frame (min, ideal,
/// offered) plus the width it is drawn at.
const KEPT_LAYOUTS: usize = 6;

/// Key identifying a cached `TextLayout`.
#[derive(PartialEq)]
pub(crate) struct LayoutCacheKey<'a> {
    pub content: &'a str,
    pub runs: &'a [StyledRun],
    pub font: FontId,
    pub size: u32,
    pub style: LayoutStyleKey,
    pub features: &'a [FontFeature],
    pub width: Option<u32>,
    pub epoch: u64,
}

struct KeptLayout {
    content: String,
    runs: Vec<StyledRun>,
    font: FontId,
    size: u32,
    style: LayoutStyleKey,
    features: Vec<FontFeature>,
    width: Option<u32>,
    epoch: u64,
    layout: Rc<TextLayout>,
}

/// The layouts that a `Text` keeps.
#[derive(Default)]
pub(crate) struct LayoutCache {
    entries: RefCell<Vec<KeptLayout>>,
}

impl LayoutCache {
    pub(crate) fn get_or_insert(
        &self,
        key: LayoutCacheKey<'_>,
        build: impl FnOnce() -> Option<TextLayout>,
    ) -> Option<Rc<TextLayout>> {
        {
            let kept = self.entries.borrow();

            if let Some(found) = kept.iter().find(|entry| {
                entry.size == key.size
                    && entry.width == key.width
                    && entry.font == key.font
                    && entry.style == key.style
                    && entry.epoch == key.epoch
                    && entry.features.as_slice() == key.features
                    && entry.content == key.content
                    && entry.runs == key.runs
            }) {
                return Some(found.layout.clone());
            }
        }

        let layout = Rc::new(build()?);
        let mut kept = self.entries.borrow_mut();

        kept.insert(
            0,
            KeptLayout {
                content: key.content.to_owned(),
                runs: key.runs.to_vec(),
                font: key.font,
                size: key.size,
                style: key.style,
                features: key.features.to_vec(),
                width: key.width,
                epoch: key.epoch,
                layout: layout.clone(),
            },
        );
        kept.truncate(KEPT_LAYOUTS);

        Some(layout)
    }
}
