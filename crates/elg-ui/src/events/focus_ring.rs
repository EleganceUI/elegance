//! The ring around the view that has keyboard focus.
//!
//! The look of the ring comes from [`FocusRingKey`] (via `.focus_ring(...)`), design tokens
//! (`classic.focus_ring.color`, `classic.focus_ring.gap`, `classic.focus_ring.width`,
//! `classic.focus_ring.radius_base`), and [`TintKey`].

use crate::environment::prop::Prop;
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::focus::{FocusKey, FocusManager};
use crate::graphics::paint::DisplayList;
use crate::styles::theme::TintKey;
use crate::tree::ElementId;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand};

/// Themeable overrides for keyboard focus rings in a view subtree.
///
/// Any field left as `None` inherits from the outer [`FocusRingKey`], the design tokens
/// (`classic.focus_ring.*`), and [`TintKey`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FocusRingStyle {
    /// Override color for the focus ring.
    pub color: Option<Color>,
    /// Override stroke width in points (`0.0` disables the ring).
    pub width: Option<f32>,
    /// Override gap (offset) outside the focused element's frame in points.
    pub offset: Option<f32>,
    /// Override corner radius in points.
    pub corner_radius: Option<f32>,
}

#[crate::dot_helpers]
impl FocusRingStyle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Disables automatic focus ring painting (sets stroke width to `0.0`).
    pub fn none() -> Self {
        Self {
            width: Some(0.0),
            ..Self::default()
        }
    }

    pub fn color(mut self, color: impl Into<Color>) -> Self {
        self.color = Some(color.into());

        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);

        self
    }

    pub fn offset(mut self, offset: f32) -> Self {
        self.offset = Some(offset);

        self
    }

    pub fn corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = Some(corner_radius);

        self
    }

    /// Combines this style with `overrides`, keeping fields from `self` where `overrides` leaves
    /// them unset.
    pub fn merged_with(self, overrides: Self) -> Self {
        Self {
            color: overrides.color.or(self.color),
            width: overrides.width.or(self.width),
            offset: overrides.offset.or(self.offset),
            corner_radius: overrides.corner_radius.or(self.corner_radius),
        }
    }
}

/// Environment key carrying [`FocusRingStyle`] overrides for the views below.
pub struct FocusRingKey;

impl EnvironmentKey for FocusRingKey {
    type Value = FocusRingStyle;

    const NAME: &'static str = "elg.focus_ring";

    fn default_value(_: &EnvironmentValues) -> FocusRingStyle {
        FocusRingStyle::default()
    }
}

/// Resolved focus ring tokens for the current environment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusRingTokens {
    pub color: Color,
    pub width: f32,
    pub offset: f32,
    pub corner_radius: f32,
}

impl EnvironmentValues {
    /// Resolves the effective focus ring tokens (color, width, offset, corner radius) from
    /// [`FocusRingKey`], design tokens (`classic.focus_ring.*`), and [`TintKey`]. A tracked read.
    pub fn focus_ring(&self) -> FocusRingTokens {
        let style = self.get::<FocusRingKey>();
        let color = style.color.unwrap_or_else(|| {
            if self
                .tokens()
                .overridden("classic.focus_ring.color")
                .is_some()
            {
                self.token_colour("classic.focus_ring.color")
            } else {
                self.get::<TintKey>()
            }
        });
        let width = style
            .width
            .unwrap_or_else(|| self.token_length("classic.focus_ring.width"))
            .max(0.0);
        let offset = style
            .offset
            .unwrap_or_else(|| self.token_length("classic.focus_ring.gap"));
        let corner_radius = style
            .corner_radius
            .unwrap_or_else(|| self.token_length("classic.focus_ring.radius_base"))
            .max(0.0);

        FocusRingTokens {
            color,
            width,
            offset,
            corner_radius,
        }
    }
}

/// How the ring is drawn: a band of `width` points that begins `gap` points outside the frame. Its
/// corners go around those of the shape that the view draws, around ones of `radius` where it
/// draws none, or at `explicit_corner_radius` when overridden via [`FocusRingStyle`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ring {
    pub color: Color,
    pub gap: f32,
    pub width: f32,
    pub radius: f32,
    pub explicit_corner_radius: Option<f32>,
}

impl Ring {
    /// The ring the environment says, from [`FocusRingKey`], the tint, and the focus ring tokens.
    pub(crate) fn of(environment: &EnvironmentValues) -> Self {
        let style = environment.get::<FocusRingKey>();
        let tokens = environment.focus_ring();

        Self {
            color: tokens.color,
            gap: tokens.offset,
            width: tokens.width,
            radius: tokens.corner_radius,
            explicit_corner_radius: style.corner_radius.map(|radius| radius.max(0.0)),
        }
    }

    /// The ring as a prop, for an element that draws it, and the focus it follows: none where the
    /// window has none.
    pub(crate) fn prop() -> Prop<Ring> {
        Prop::from_environment(Ring::of)
    }

    /// The window's focus, if the environment has it.
    pub(crate) fn focus_of(environment: &EnvironmentValues) -> Option<FocusManager> {
        environment.get::<FocusKey>()
    }

    /// Adds the ring around `frame` to `list` if the element `id` has focus and the ring shows.
    /// `corners` are those of what the element draws.
    pub(crate) fn paint(
        &self,
        focus: &FocusManager,
        id: ElementId,
        frame: Rect,
        corners: Option<CornerRadii>,
        list: &mut DisplayList,
    ) {
        if !focus.ring_on(id) || self.width <= 0.0 || self.color.a <= 0.0 {
            return;
        }

        let reach = self.gap + self.width;
        let radii = match self.explicit_corner_radius {
            Some(radius) => CornerRadii::all(radius),
            None => {
                let around = corners.unwrap_or(CornerRadii::all(self.radius));
                // A corner that is not round stays one.
                let outside = |radius: f32| if radius > 0.0 { radius + reach } else { 0.0 };

                CornerRadii {
                    top_left: outside(around.top_left),
                    top_right: outside(around.top_right),
                    bottom_right: outside(around.bottom_right),
                    bottom_left: outside(around.bottom_left),
                }
            }
        };
        let ring = Command::Rect(RectCommand {
            rect: frame.outset(reach),
            radii,
            fill: ShapeStyle::Color(Color::CLEAR),
            border: self.color,
            border_width: self.width,
        });

        list.hold_ring(vec![ring], frame, reach);
    }
}
