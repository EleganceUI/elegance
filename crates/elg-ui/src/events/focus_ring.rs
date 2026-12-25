//! The ring around the view that has keyboard focus.
//!
//! The tokens say how it looks, and so an app says it once, on what is around all of its views:
//! `.tokens(TokenSet::new().length("classic.focus_ring.gap", 0.0))` for a ring that touches the view,
//! `classic.focus_ring.width` for how thick it is, and the tint for its colour.

use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::events::focus::{FocusKey, FocusManager};
use crate::graphics::paint::DisplayList;
use crate::styles::theme::TintKey;
use crate::tree::ElementId;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand};

/// How the ring is drawn: a band of `width` points that begins `gap` points outside the frame,
/// with rounded corners, in the tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ring {
    pub color: Color,
    pub gap: f32,
    pub width: f32,
    pub radius: f32,
}

impl Ring {
    /// The ring the environment says, from the tint and the tokens of the focus ring.
    pub(crate) fn of(environment: &EnvironmentValues) -> Self {
        let gap = environment.token_length("classic.focus_ring.gap");

        Self {
            color: environment.get::<TintKey>(),
            gap,
            width: environment.token_length("classic.focus_ring.width"),
            radius: environment.token_length("classic.focus_ring.radius_base") + gap,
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
    pub(crate) fn paint(
        &self,
        focus: &FocusManager,
        id: ElementId,
        frame: Rect,
        list: &mut DisplayList,
    ) {
        if !focus.ring_on(id) {
            return;
        }

        let reach = self.gap + self.width;
        let ring = Command::Rect(RectCommand {
            rect: frame.outset(reach),
            radii: CornerRadii::all(self.radius),
            fill: ShapeStyle::Color(Color::new(0.0, 0.0, 0.0, 0.0)),
            border: self.color,
            border_width: self.width,
        });

        list.hold_ring(vec![ring], frame, reach);
    }
}
