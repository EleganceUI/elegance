//! Tooltips: a hint that is shown near a view while the pointer rests on it.

use crate::environment::prop::{IntoProp, Number, Prop};
use crate::environment::{Environment, EnvironmentValues};
use crate::events::event_element::handled;
use crate::events::{EventHandler, EventResult, HoverDelay};
use crate::ext::{LayoutExt, TextExt};
use crate::floating::floating_view::{FloatingKind, StyleMotion, floating_view};
use crate::floating::{
    FloatingAlignment, FloatingBoundary, FloatingDismiss, FloatingEdge, FloatingOptions,
    FloatingOverflow, FloatingPlacement, PopupMotion,
};
use crate::styles::theme::ThemeColor;
use crate::text::font::{Font, Weight};
use crate::tree::ElementId;
use crate::view::{LowerContext, View, ViewNode};
use elg_geometry::{EdgeInsets, Point, Rect};
use elg_reactive::{Binding, State, untrack};
use std::rc::Rc;

/// How a tooltip is shown.
#[derive(Clone)]
pub struct TooltipOptions {
    /// Whether it shows at all, as where there is nothing to say. Without it the view is as one that has no tooltip.
    pub enabled: Prop<bool>,
    /// Below the view, a little away from it, and above it when there is no room.
    pub placement: FloatingPlacement,
    /// The place in the view that it is near instead of all of it.
    pub at: Option<Prop<Rect>>,
    pub boundary: FloatingBoundary,
    /// How long the pointer rests on the view before the tooltip shows, in seconds.
    pub delay: f64,
    /// What it does as it comes and goes; unset, what the style says, and `PopupMotion::none()` for
    /// none whatever the style says.
    pub motion: Option<PopupMotion>,
    /// Optional style override for this tooltip; unset inherits [`TooltipStyleKey`].
    pub style: Option<AnyTooltipStyle>,
}

impl Default for TooltipOptions {
    fn default() -> Self {
        Self {
            enabled: Prop::Value(true),
            placement: FloatingPlacement {
                edge: FloatingEdge::Bottom,
                spacing: 4.0,
                ..FloatingPlacement::default()
            },
            at: None,
            boundary: FloatingBoundary::default(),
            delay: 0.6,
            motion: None,
            style: None,
        }
    }
}

/// What a [`TooltipStyle`] draws a tooltip from.
#[derive(Clone)]
pub struct TooltipConfiguration {
    content: View,
}

impl TooltipConfiguration {
    /// What the tooltip shows.
    pub fn content(&self) -> View {
        self.content.clone()
    }
}

/// How the panel of a tooltip looks. The body is made each time the tooltip shows, where the
/// environment of the view it is for is current.
pub trait TooltipStyle: 'static {
    fn make_body(&self, tooltip: TooltipConfiguration) -> View;

    /// How tooltips come and go, unless a tooltip is given its own: with none, at once.
    fn motion(&self) -> Option<PopupMotion> {
        None
    }
}

crate::environment::define_style_key! {
    any = AnyTooltipStyle,
    key = TooltipStyleKey,
    trait = TooltipStyle,
    name = "elg.tooltip_style",
    default = DefaultTooltipStyle,
    any_doc = "A style of tooltips as the environment holds it.",
    key_doc = "The style of the tooltips below.",
}

/// Small text on a raised panel with rounded corners, an outline and a shadow.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultTooltipStyle;

impl TooltipStyle for DefaultTooltipStyle {
    fn make_body(&self, tooltip: TooltipConfiguration) -> View {
        let body = tooltip
            .content()
            .font(Font::platform(12.0, Weight::Regular))
            .foreground_style(ThemeColor::Primary)
            .padding_insets(EdgeInsets::symmetric(8.0, 5.0));

        crate::floating::floating_card(body, 5.0, 6.0)
    }
}

/// Just the content.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainTooltipStyle;

impl TooltipStyle for PlainTooltipStyle {
    fn make_body(&self, tooltip: TooltipConfiguration) -> View {
        tooltip.content()
    }
}

/// Follows the pointer resting on the view, and a press on it, which hides the tooltip.
struct TooltipHandler {
    shown: State<bool>,
    delay: f64,
}

impl EventHandler for TooltipHandler {
    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay {
            enter: self.delay,
            exit: 0.0,
        })
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        self.shown.set(inside);

        EventResult {
            redraw: true,
            ..EventResult::NONE
        }
    }

    fn hover_ends_on_press(&self) -> bool {
        true
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.delay = other.delay;

        true
    }
}

struct TooltipShared {
    shown: State<bool>,
    inner: std::cell::RefCell<View>,
}

pub(crate) struct TooltipNode {
    pub(crate) anchor: View,
    pub(crate) content: Rc<dyn Fn() -> View>,
    pub(crate) options: TooltipOptions,
}

impl TooltipNode {
    fn build(&self, shown: State<bool>, environment: &EnvironmentValues) -> View {
        let content = self.content.clone();
        let style_override = self.options.style.clone();
        let style_motion = match &style_override {
            Some(style) => StyleMotion::Fixed(style.0.motion()),
            None => StyleMotion::FromEnvironment(|environment| {
                environment.get::<TooltipStyleKey>().0.motion()
            }),
        };
        let panel = move |_: &EnvironmentValues| {
            let style = style_override
                .clone()
                .unwrap_or_else(|| untrack(|| Environment::<TooltipStyleKey>::new().get()));

            style
                .0
                .make_body(TooltipConfiguration { content: content() })
        };
        let (enabled, here) = (self.options.enabled.clone(), environment.clone());
        let is_presented = Binding::new(
            move || shown.get() && enabled.get(&here),
            move |presented| shown.set(presented),
        );
        let anchor = floating_view(
            self.anchor.clone(),
            is_presented,
            Rc::new(panel),
            FloatingOptions {
                placement: self.options.placement,
                at: self.options.at.clone(),
                boundary: self.options.boundary,
                // It closes as the pointer leaves, or its view goes out of sight.
                dismiss: FloatingDismiss {
                    outside_click: false,
                    escape: false,
                    out_of_sight: true,
                },
                motion: self.options.motion.clone(),
            },
            FloatingKind {
                look_only: true,
                style_motion: Some(style_motion),
                ..FloatingKind::default()
            },
        );
        let delay = self.options.delay;

        handled(anchor, move |_| {
            crate::events::event_element::handler_ref(TooltipHandler { shown, delay })
        })
    }
}

impl ViewNode for TooltipNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let shown = State::new(false);
        let inner = self.build(shown, context.environment());
        let id = inner.lower(context);

        context.tree().keep_binding(
            id,
            "tooltip",
            Rc::new(TooltipShared {
                shown,
                inner: std::cell::RefCell::new(inner),
            }),
        );

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        if old
            .as_any()
            .and_then(|old| old.downcast_ref::<TooltipNode>())
            .is_none()
        {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "tooltip")
            .and_then(|shared| shared.downcast::<TooltipShared>().ok())
        else {
            return false;
        };

        let next = self.build(shared.shown, context.environment());
        let prev = shared.inner.borrow().clone();

        if matches!(
            next.update_outcome(&prev, id, 0, context),
            crate::view::update::UpdateOutcome::Updated
        ) {
            shared.inner.replace(next);

            true
        } else {
            false
        }
    }
}

#[crate::dot_helpers]
impl TooltipOptions {
    /// Whether it shows at all, static or reactive, as where there is nothing to say: without it the view is as one
    /// that has no tooltip.
    pub fn enabled(mut self, enabled: impl IntoProp<bool>) -> Self {
        self.enabled = enabled.into_prop();

        self
    }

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

    /// The place in the view that it is near instead of all of it, from the top left corner of the view. It goes with
    /// a place that moves while it is open.
    pub fn at(mut self, at: impl IntoProp<Rect>) -> Self {
        self.at = Some(at.into_prop());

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

    /// How long the pointer rests on the view before the tooltip shows, in seconds.
    pub fn delay(mut self, seconds: f64) -> Self {
        self.delay = seconds;

        self
    }

    /// Overrides the style of this tooltip.
    pub fn style(mut self, style: impl TooltipStyle) -> Self {
        self.style = Some(AnyTooltipStyle::new(style));

        self
    }
}
