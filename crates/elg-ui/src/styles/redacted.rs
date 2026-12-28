//! Skeleton placeholders for loading views: an environment flag and style that render text and
//! standard controls as rounded placeholder bars while preserving their measured layout.

use crate::environment::prop::Prop;
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::graphics::paint::DisplayList;
use crate::styles::theme::ThemeColor;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand};
use elg_text::{TextAlignment, TextLayout};

/// Whether views below render as rounded skeleton placeholders instead of live content.
pub struct RedactedKey;

impl EnvironmentKey for RedactedKey {
    type Value = bool;
    const NAME: &'static str = "elg.redacted";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// The fill used for redacted skeleton placeholders below. Defaults to a translucent tertiary
/// theme colour that adapts to the current theme and colour scheme.
pub struct RedactionStyleKey;

impl EnvironmentKey for RedactionStyleKey {
    type Value = ShapeStyle;
    const NAME: &'static str = "elg.redaction_style";

    fn default_value(environment: &EnvironmentValues) -> ShapeStyle {
        ShapeStyle::Color(environment.color(ThemeColor::Tertiary).with_opacity(0.35))
    }
}

/// Tracks whether the environment is redacted, resolving the active placeholder fill only while
/// redaction is enabled.
pub(crate) fn redaction_prop() -> Prop<Option<ShapeStyle>> {
    Prop::from_environment(|environment| {
        environment
            .get::<RedactedKey>()
            .then(|| environment.get::<RedactionStyleKey>())
    })
}

/// Default corner radius for a redacted control placeholder of `frame`.
pub(crate) fn control_placeholder_radius(frame: Rect) -> f32 {
    (frame.height * 0.25).clamp(4.0, 8.0)
}

/// Paints a single rounded skeleton placeholder rectangle covering `frame`.
pub(crate) fn paint_placeholder(
    frame: Rect,
    fill: &ShapeStyle,
    radius: f32,
    list: &mut DisplayList,
) {
    if frame.width <= 0.0 || frame.height <= 0.0 {
        return;
    }

    let radius = radius
        .min(frame.width * 0.5)
        .min(frame.height * 0.5)
        .max(0.0);

    list.commands.push(Command::Rect(RectCommand {
        rect: frame,
        radii: CornerRadii::all(radius),
        fill: fill.clone(),
        border: Color::CLEAR,
        border_width: 0.0,
    }));
}

/// Paints one rounded skeleton bar per non-empty line of `text`, matching alignment and line
/// metrics.
pub(crate) fn paint_text_placeholder(
    text: &TextLayout,
    frame: Rect,
    alignment: TextAlignment,
    fill: &ShapeStyle,
    list: &mut DisplayList,
) {
    for (index, line) in text.lines().iter().enumerate() {
        let width = line.width.min(frame.width);

        if width <= 0.0 {
            continue;
        }

        let bounds = text.line_bounds(index);
        let bar_h = (bounds.text_height * 0.72).max(4.0).min(bounds.text_height);
        let x = frame.x + text.line_offset(index, frame.width, alignment);
        let y = frame.y + bounds.top + bounds.text_top + (bounds.text_height - bar_h) * 0.5;
        let radius = (bar_h * 0.35).min(width * 0.5);

        paint_placeholder(Rect::new(x, y, width, bar_h), fill, radius, list);
    }
}
