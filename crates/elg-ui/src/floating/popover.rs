//! Popovers: content shown near a view, in a panel that a style draws.

use crate::controls::control::IntoBinding;
use crate::environment::prop::{IntoProp, Number, Prop};
use crate::environment::{Environment, EnvironmentValues};
use crate::floating::floating_view::{FloatingKind, StyleMotion, floating_view};
use crate::floating::opened_at::OpenedAt;
use crate::floating::{
    FloatingAlignment, FloatingBoundary, FloatingDismiss, FloatingEdge, FloatingOptions,
    FloatingOverflow, FloatingPlacement, PopupMotion,
};
use crate::layout::modifiers::ViewExt;
use crate::view::{IntoView, View};
use elg_geometry::Point;
use elg_paint::{Color, Shadow};
use elg_reactive::{Binding, untrack};
use std::cell::RefCell;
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
    /// Optional style override for this popover; unset inherits [`PopoverStyleKey`].
    pub style: Option<AnyPopoverStyle>,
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
            style: None,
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

crate::environment::define_style_key! {
    any = AnyPopoverStyle,
    key = PopoverStyleKey,
    trait = PopoverStyle,
    name = "elg.popover_style",
    default = DefaultPopoverStyle,
    any_doc = "A style of popovers as the environment holds it.",
    key_doc = "The style of the popovers below.",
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
        let body =
            popover.content().padding(Prop::from_fn(
                move || {
                    if padded.is_padded() { 12.0 } else { 0.0 }
                },
            ));

        crate::floating::floating_card(body, 10.0, 12.0)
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

    /// Overrides the style of this popover.
    pub fn style(mut self, style: impl PopoverStyle) -> Self {
        self.style = Some(AnyPopoverStyle::new(style));

        self
    }
}

/// Popovers near a view.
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
        popover_near(
            self.into_view(),
            is_presented.into_binding(),
            Rc::new(move || content().into_view()),
            options(PopoverOptions::default()),
            None,
        )
    }
}

impl<V: IntoView> PopoverExt for V {}

/// `view`, with what `content` makes in a panel near it while `is_presented` is true: near the place in it that `at`
/// holds then, if one is given.
pub(crate) fn popover_near(
    view: View,
    is_presented: Binding<bool>,
    content: Rc<dyn Fn() -> View>,
    options: PopoverOptions,
    at: Option<Rc<RefCell<Option<OpenedAt>>>>,
) -> View {
    let padded = options.padded;
    let style_override = options.style;
    let style_motion = match &style_override {
        Some(style) => StyleMotion::Fixed(style.0.motion()),
        None => StyleMotion::FromEnvironment(|environment| {
            environment.get::<PopoverStyleKey>().0.motion()
        }),
    };
    let panel = move |environment: &EnvironmentValues| {
        let style = style_override
            .clone()
            .unwrap_or_else(|| untrack(|| Environment::<PopoverStyleKey>::new().get()));

        style.0.make_body(PopoverConfiguration {
            content: content(),
            padded: padded.clone(),
            environment: environment.clone(),
        })
    };

    floating_view(
        view,
        is_presented,
        Rc::new(panel),
        FloatingOptions {
            placement: options.placement,
            boundary: options.boundary,
            dismiss: FloatingDismiss::default(),
            motion: options.motion,
        },
        FloatingKind {
            style_motion: Some(style_motion),
            // A place is one in a text that is written in.
            leaves_keys: at.is_some(),
            at,
            ..FloatingKind::default()
        },
    )
}
