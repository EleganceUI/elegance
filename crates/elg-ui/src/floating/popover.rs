//! Popovers: content shown near a view, in a panel that a style draws.

use crate::controls::control::IntoBinding;
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::{IntoProp, Number, Prop};
use crate::environment::{Environment, EnvironmentKey, EnvironmentValues};
use crate::floating::floating_view::{FloatingKind, floating_view};
use crate::floating::{
    FloatingAlignment, FloatingBoundary, FloatingDismiss, FloatingEdge, FloatingOptions,
    FloatingOverflow, FloatingPlacement, PopupMotion,
};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::shapes::Shape;
use crate::layout::modifiers::ViewExt;
use crate::styles::theme::ThemeColor;
use crate::view::{IntoView, View};
use elg_geometry::Point;
use elg_paint::{Color, Shadow};
use elg_reactive::untrack;
use std::rc::Rc;

/// How a popover is shown.
#[derive(Clone)]
pub struct PopoverOptions {
    /// Below the view, centred on it, and the opposite side when there is no room.
    pub placement: FloatingPlacement,
    pub boundary: FloatingBoundary,
    /// Whether the content has space around it.
    pub padded: Prop<bool>,
    /// What it does as it comes and goes; unset, what the style says, and `PopupMotion::none()` for
    /// none whatever the style says.
    pub motion: Option<PopupMotion>,
}

impl Default for PopoverOptions {
    fn default() -> Self {
        Self {
            placement: FloatingPlacement {
                alignment: FloatingAlignment::Center,
                spacing: 4.0,
                ..FloatingPlacement::default()
            },
            boundary: FloatingBoundary::default(),
            padded: true.into_prop(),
            motion: None,
        }
    }
}

/// What a [`PopoverStyle`] draws a popover from.
#[derive(Clone)]
pub struct PopoverConfiguration {
    content: View,
    padded: Prop<bool>,
    environment: EnvironmentValues,
}

impl PopoverConfiguration {
    /// What the popover shows.
    pub fn content(&self) -> View {
        self.content.clone()
    }

    /// Whether the content has space around it. A tracked read.
    pub fn is_padded(&self) -> bool {
        self.padded.get(&self.environment)
    }
}

/// How the panel of a popover looks. The body is made each time the popover opens, where the
/// environment of the view that opens it is current.
pub trait PopoverStyle: 'static {
    fn make_body(&self, popover: PopoverConfiguration) -> View;

    /// How popovers come and go, unless a popover is given its own: with none, at once.
    fn motion(&self) -> Option<PopupMotion> {
        None
    }
}

/// A style of popovers as the environment holds it.
#[derive(Clone)]
pub struct AnyPopoverStyle(Rc<dyn PopoverStyle>);

impl AnyPopoverStyle {
    pub fn new(style: impl PopoverStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the popovers below.
pub struct PopoverStyleKey;

impl EnvironmentKey for PopoverStyleKey {
    type Value = AnyPopoverStyle;

    const NAME: &'static str = "elg.popover_style";

    fn default_value(_: &EnvironmentValues) -> AnyPopoverStyle {
        AnyPopoverStyle::new(DefaultPopoverStyle)
    }
}

/// The shadow that floating panels have.
pub(crate) fn panel_shadow(radius: f32) -> Shadow {
    Shadow {
        color: Color::new(0.0, 0.0, 0.0, 0.28),
        radius,
        x: 0.0,
        y: 3.0,
        spread: 0.0,
    }
}

/// A raised panel with rounded corners, an outline and a shadow, the content with space around it.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultPopoverStyle;

impl PopoverStyle for DefaultPopoverStyle {
    fn make_body(&self, popover: PopoverConfiguration) -> View {
        let padded = popover.clone();

        popover
            .content()
            .padding(Prop::from_fn(
                move || {
                    if padded.is_padded() { 12.0 } else { 0.0 }
                },
            ))
            .clip_shape(Shape::rounded_rectangle(10.0))
            .background_in(ThemeColor::Surface, Shape::rounded_rectangle(10.0))
            .overlay(Shape::rounded_rectangle(10.0).stroke_border(ThemeColor::Outline, 1.0))
            .shadow(panel_shadow(12.0))
    }
}

/// Just the content.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainPopoverStyle;

impl PopoverStyle for PlainPopoverStyle {
    fn make_body(&self, popover: PopoverConfiguration) -> View {
        popover.content()
    }
}

#[crate::dot_helpers]
impl PopoverOptions {
    /// Where it goes, as `placement` changes the placement it has.
    pub fn placement(
        mut self,
        placement: impl FnOnce(FloatingPlacement) -> FloatingPlacement,
    ) -> Self {
        self.placement = placement(self.placement);

        self
    }

    /// The side of the view it is on.
    pub fn edge(mut self, edge: impl Into<FloatingEdge>) -> Self {
        let edge = edge.into();

        self.placement.edge = edge;

        self
    }

    /// How it lines up with the view along that side.
    pub fn alignment(mut self, alignment: impl Into<FloatingAlignment>) -> Self {
        let alignment = alignment.into();

        self.placement.alignment = alignment;

        self
    }

    /// What it does when the room on that side runs out while it is open.
    pub fn overflow(mut self, overflow: impl Into<FloatingOverflow>) -> Self {
        let overflow = overflow.into();

        self.placement.overflow = overflow;

        self
    }

    /// The space between it and the view, in points.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.placement.spacing = spacing.to_f32();

        self
    }

    /// How far it is moved after it was placed, in points.
    pub fn offset(mut self, offset: impl Into<Point>) -> Self {
        let offset = offset.into();

        self.placement.offset = offset;

        self
    }

    /// Where its top leading corner is, in the view's coordinates, instead of at a side.
    pub fn position(mut self, position: impl Into<Point>) -> Self {
        let position = position.into();

        self.placement.position = Some(position);

        self
    }

    /// Where it is drawn and kept within.
    pub fn boundary(mut self, boundary: impl Into<FloatingBoundary>) -> Self {
        let boundary = boundary.into();

        self.boundary = boundary;

        self
    }

    /// What it does as it comes and goes.
    pub fn motion(mut self, motion: PopupMotion) -> Self {
        self.motion = Some(motion);

        self
    }

    /// Whether the content has space around it.
    pub fn padded(mut self, padded: impl IntoProp<bool>) -> Self {
        self.padded = padded.into_prop();

        self
    }
}

/// Popovers near a view, and the style of the popovers inside it.
#[crate::dot_helpers]
pub trait PopoverExt: IntoView + Sized {
    /// Shows what `content` makes in a panel near this view while `is_presented` is true. A press
    /// outside it, or Escape, sets `is_presented` to false.
    fn popover<V: IntoView>(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> V + 'static,
    ) -> View {
        self.popover_with(is_presented, content, |options| options)
    }

    /// The same, with the options that `options` sets on the defaults: `.popover(shown, content,
    /// edge: .trailing)` in `elg!`.
    fn popover_with<V: IntoView>(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> V + 'static,
        options: impl FnOnce(PopoverOptions) -> PopoverOptions,
    ) -> View {
        let options = options(PopoverOptions::default());
        let padded = options.padded;
        let panel = move |environment: &EnvironmentValues| {
            let style = untrack(|| Environment::<PopoverStyleKey>::new().get());

            style.0.make_body(PopoverConfiguration {
                content: content().into_view(),
                padded: padded.clone(),
                environment: environment.clone(),
            })
        };

        floating_view(
            self.into_view(),
            is_presented.into_binding(),
            Rc::new(panel),
            FloatingOptions {
                placement: options.placement,
                boundary: options.boundary,
                dismiss: FloatingDismiss::default(),
                motion: options.motion,
            },
            FloatingKind {
                style_motion: Some(|environment| environment.get::<PopoverStyleKey>().0.motion()),
                ..FloatingKind::default()
            },
        )
    }

    /// The style of the popovers inside this view.
    fn popover_style(self, style: impl PopoverStyle) -> View {
        self.environment::<PopoverStyleKey>(AnyPopoverStyle::new(style))
    }
}

impl<V: IntoView> PopoverExt for V {}
