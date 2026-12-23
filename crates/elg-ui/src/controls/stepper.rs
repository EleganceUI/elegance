//! The stepper: discrete increment and decrement buttons bound to a numeric value, with optional
//! label, range clamping, wrap-around, and keyboard support.

use crate::accessibility::{AccessRole, AccessibilitySpec, with_accessibility};
use crate::controls::button::{Button, ButtonConfiguration, ButtonExt, ButtonStyle, IntoLabel};
use crate::controls::control::IntoBinding;
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::{Number, Prop};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::event_element::DisabledKey;
use crate::events::handlers::EventExt;
use crate::events::{KeyKind, PointerStyle};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::shapes::{Rectangle, Shape, ShapeExt};
use crate::layout::modifiers::ViewExt;
use crate::stacks::{HStack, Spacer};
use crate::styles::theme::ThemeColor;
use crate::text::Text;
use crate::text::font::{Font, FontExt, Weight};
use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::VerticalAlignment;
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::{Binding, untrack};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// What a [`StepperStyle`] draws a stepper from: its optional label, step actions, and bounds
/// availability. Reads are tracked; the body of a style is made once.
#[derive(Clone)]
pub struct StepperConfiguration {
    label: Option<View>,
    increment: Rc<dyn Fn()>,
    decrement: Rc<dyn Fn()>,
    can_increment: Rc<dyn Fn() -> bool>,
    can_decrement: Rc<dyn Fn() -> bool>,
    enabled: Rc<dyn Fn() -> bool>,
}

impl StepperConfiguration {
    /// The optional label beside the step buttons.
    pub fn label(&self) -> Option<View> {
        self.label.clone()
    }

    /// Increases the value by one step.
    pub fn increment(&self) {
        (self.increment)();
    }

    /// Decreases the value by one step.
    pub fn decrement(&self) {
        (self.decrement)();
    }

    /// Whether incrementing is currently allowed. A tracked read.
    pub fn can_increment(&self) -> bool {
        (self.can_increment)()
    }

    /// Whether decrementing is currently allowed. A tracked read.
    pub fn can_decrement(&self) -> bool {
        (self.can_decrement)()
    }

    /// False inside `.disabled(true)`. A tracked read.
    pub fn is_enabled(&self) -> bool {
        (self.enabled)()
    }
}

/// How a stepper looks. The stepper owns value clamping and stepping; the style draws its buttons
/// and optional label.
pub trait StepperStyle: 'static {
    fn make_body(&self, stepper: StepperConfiguration) -> View;
}

/// A style of steppers as the environment holds it.
#[derive(Clone)]
pub struct AnyStepperStyle(Rc<dyn StepperStyle>);

impl AnyStepperStyle {
    pub fn new(style: impl StepperStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the steppers below, which is read when a stepper is made.
pub struct StepperStyleKey;

impl EnvironmentKey for StepperStyleKey {
    type Value = AnyStepperStyle;

    const NAME: &'static str = "elg.stepper_style";

    fn default_value(_: &EnvironmentValues) -> AnyStepperStyle {
        AnyStepperStyle::new(DefaultStepperStyle)
    }
}

/// The style of the steppers inside a view.
#[crate::dot_helpers]
pub trait StepperExt: IntoView + Sized {
    fn stepper_style(self, style: impl StepperStyle) -> View {
        self.environment::<StepperStyleKey>(AnyStepperStyle::new(style))
    }
}

impl<V: IntoView> StepperExt for V {}

#[derive(Clone, Copy)]
struct StepperBounds {
    min: Option<f64>,
    max: Option<f64>,
    step: f64,
    wrap: bool,
}

impl StepperBounds {
    fn sanitized(self) -> Self {
        let min = self.min.filter(|v| v.is_finite());
        let max = self.max.filter(|v| v.is_finite());
        let (min, max) = match (min, max) {
            (Some(lo), Some(hi)) if lo > hi => (Some(hi), Some(lo)),
            other => other,
        };
        let step = if self.step.is_finite() && self.step > 0.0 {
            self.step
        } else {
            1.0
        };
        let wrap = self.wrap && min.is_some() && max.is_some();

        Self {
            min,
            max,
            step,
            wrap,
        }
    }

    fn clamp(self, value: f64) -> f64 {
        let mut v = if value.is_finite() { value } else { 0.0 };
        if let Some(min) = self.min {
            v = v.max(min);
        }
        if let Some(max) = self.max {
            v = v.min(max);
        }
        v
    }

    fn can_increment(self, current: f64) -> bool {
        if self.wrap {
            return true;
        }
        match self.max {
            Some(max) => !current.is_finite() || current < max - 1e-9,
            None => true,
        }
    }

    fn can_decrement(self, current: f64) -> bool {
        if self.wrap {
            return true;
        }
        match self.min {
            Some(min) => !current.is_finite() || current > min + 1e-9,
            None => true,
        }
    }

    fn step_up(self, current: f64) -> f64 {
        let current = if current.is_finite() { current } else { 0.0 };
        let next = current + self.step;
        if self.wrap
            && let (Some(min), Some(max)) = (self.min, self.max)
            && current >= max - 1e-9
        {
            return min;
        }
        self.clamp(next)
    }

    fn step_down(self, current: f64) -> f64 {
        let current = if current.is_finite() { current } else { 0.0 };
        let next = current - self.step;
        if self.wrap
            && let (Some(min), Some(max)) = (self.min, self.max)
            && current <= min + 1e-9
        {
            return max;
        }
        self.clamp(next)
    }
}

/// A discrete increment/decrement control bound to a numeric value.
pub struct Stepper {
    label: Option<View>,
    value: Binding<f64>,
    bounds: StepperBounds,
}

#[crate::dot_helpers]
impl Stepper {
    /// A stepper editing a `f64` binding without a label.
    pub fn new(value: impl IntoBinding<f64>) -> Self {
        Self {
            label: None,
            value: value.into_binding(),
            bounds: StepperBounds {
                min: None,
                max: None,
                step: 1.0,
                wrap: false,
            },
        }
    }

    /// A stepper editing an `f32` binding.
    pub fn float(value: impl IntoBinding<f32>) -> Self {
        let binding = value.into_binding();
        let mapped = Binding::new(
            move || f64::from(binding.get()),
            move |next| binding.set(next as f32),
        );

        Self::new(mapped)
    }

    /// A stepper editing an `i32` binding.
    pub fn integer(value: impl IntoBinding<i32>) -> Self {
        let binding = value.into_binding();
        let mapped = Binding::new(
            move || f64::from(binding.get()),
            move |next| {
                binding.set(next.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32)
            },
        );

        Self::new(mapped)
    }

    /// Sets the label shown beside the stepper buttons.
    pub fn label(mut self, label: impl IntoLabel) -> Self {
        self.label = Some(label.into_label());

        self
    }

    /// Sets the lower bound.
    pub fn min(mut self, min: impl Number) -> Self {
        self.bounds.min = Some(f64::from(min.to_f32()));

        self
    }

    /// Sets the upper bound.
    pub fn max(mut self, max: impl Number) -> Self {
        self.bounds.max = Some(f64::from(max.to_f32()));

        self
    }

    /// Sets both minimum and maximum bounds from an inclusive range.
    pub fn range(mut self, range: RangeInclusive<f64>) -> Self {
        self.bounds.min = Some(*range.start());
        self.bounds.max = Some(*range.end());

        self
    }

    /// Sets the increment/decrement amount (defaults to `1.0`).
    pub fn step(mut self, step: impl Number) -> Self {
        self.bounds.step = f64::from(step.to_f32());

        self
    }

    /// When true (and both `min` and `max` are set), stepping past one end wraps to the other.
    pub fn wrap(mut self, wrap: bool) -> Self {
        self.bounds.wrap = wrap;

        self
    }
}

impl IntoView for Stepper {
    fn into_view(self) -> View {
        let value = self.value;
        let bounds = self.bounds.sanitized();

        let body = View::new(StepperNode {
            label: self.label,
            value,
            bounds,
        });

        let body = body.on_key(move |event| {
            if event.kind != KeyKind::Down {
                return false;
            }
            match event.key {
                Key::Up | Key::Right => {
                    let current = untrack(|| value.get());
                    if bounds.can_increment(current) {
                        value.set(bounds.step_up(current));
                    }
                    true
                }
                Key::Down | Key::Left => {
                    let current = untrack(|| value.get());
                    if bounds.can_decrement(current) {
                        value.set(bounds.step_down(current));
                    }
                    true
                }
                Key::Home => {
                    if let Some(min) = bounds.min {
                        value.set(min);
                        true
                    } else {
                        false
                    }
                }
                Key::End => {
                    if let Some(max) = bounds.max {
                        value.set(max);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        });

        with_accessibility(
            body,
            AccessibilitySpec {
                role: Some(AccessRole::Stepper),
                value: Some(Prop::from_fn(move || format!("{}", value.get()))),
                ..AccessibilitySpec::default()
            },
        )
    }
}

struct StepperNode {
    label: Option<View>,
    value: Binding<f64>,
    bounds: StepperBounds,
}

// TODO(update): update in place (`ViewNode::update`) by swapping the binding, label, and bounds.
impl ViewNode for StepperNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = untrack(|| context.environment().get::<StepperStyleKey>());
        let environment = context.environment().clone();
        let value = self.value;
        let bounds = self.bounds;

        let enabled: Rc<dyn Fn() -> bool> = {
            let env = environment.clone();
            Rc::new(move || !env.get::<DisabledKey>())
        };
        let can_increment: Rc<dyn Fn() -> bool> = {
            let enabled = enabled.clone();
            Rc::new(move || enabled() && bounds.can_increment(value.get()))
        };
        let can_decrement: Rc<dyn Fn() -> bool> = {
            let enabled = enabled.clone();
            Rc::new(move || enabled() && bounds.can_decrement(value.get()))
        };
        let increment: Rc<dyn Fn()> = {
            let env = environment.clone();
            Rc::new(move || {
                if !untrack(|| env.get::<DisabledKey>()) {
                    let current = untrack(|| value.get());
                    if bounds.can_increment(current) {
                        value.set(bounds.step_up(current));
                    }
                }
            })
        };
        let decrement: Rc<dyn Fn()> = Rc::new(move || {
            if !untrack(|| environment.get::<DisabledKey>()) {
                let current = untrack(|| value.get());
                if bounds.can_decrement(current) {
                    value.set(bounds.step_down(current));
                }
            }
        });

        let config = StepperConfiguration {
            label: self.label.clone(),
            increment,
            decrement,
            can_increment,
            can_decrement,
            enabled,
        };

        style.0.make_body(config).lower(context)
    }
}

struct StepButtonStyle {
    active: Rc<dyn Fn() -> bool>,
}

impl ButtonStyle for StepButtonStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let (state, active) = (button.clone(), self.active.clone());
        let background = Prop::from_environment(move |environment: &EnvironmentValues| {
            let color = if !active() {
                Color::CLEAR
            } else if state.is_pressed() {
                environment.color(ThemeColor::Outline).with_opacity(0.45)
            } else if state.is_hovered() {
                environment.color(ThemeColor::Outline).with_opacity(0.22)
            } else {
                Color::CLEAR
            };
            ShapeStyle::Color(color)
        });

        let active_fg = self.active.clone();
        let foreground = Prop::from_environment(move |environment: &EnvironmentValues| {
            environment.color(if active_fg() {
                ThemeColor::Primary
            } else {
                ThemeColor::Tertiary
            })
        });

        let active_cursor = self.active.clone();
        let cursor = Prop::from_fn(move || {
            if active_cursor() {
                PointerStyle::Pointer
            } else {
                PointerStyle::Automatic
            }
        });

        button
            .label()
            .font(Font::platform(14.0, Weight::Medium))
            .foreground_style(foreground)
            .frame(32.0, 26.0)
            .background(background)
            .pointer_style(cursor)
    }
}

/// The default stepper look: an optional label beside a compact segmented `− | +` pill.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultStepperStyle;

impl StepperStyle for DefaultStepperStyle {
    fn make_body(&self, stepper: StepperConfiguration) -> View {
        let dec_cfg = stepper.clone();
        let dec_active: Rc<dyn Fn() -> bool> = {
            let cfg = stepper.clone();
            Rc::new(move || cfg.can_decrement())
        };
        let dec_button = Button::new(Text::new("−"), move || dec_cfg.decrement())
            .into_view()
            .button_style(StepButtonStyle { active: dec_active });

        let inc_cfg = stepper.clone();
        let inc_active: Rc<dyn Fn() -> bool> = {
            let cfg = stepper.clone();
            Rc::new(move || cfg.can_increment())
        };
        let inc_button = Button::new(Text::new("+"), move || inc_cfg.increment())
            .into_view()
            .button_style(StepButtonStyle { active: inc_active });

        let divider = Rectangle.fill(ThemeColor::Outline).frame(1.0, 16.0);

        let shape = Shape::rounded_rectangle(7.0);
        let buttons = HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(0.0)
            .child(dec_button)
            .child(divider)
            .child(inc_button)
            .into_view()
            .clip_shape(shape.clone())
            .background_in(ThemeColor::SurfaceRaised, shape.clone())
            .overlay(shape.stroke_border(ThemeColor::Outline, 1.0));

        match stepper.label() {
            Some(label) => {
                let enabled = stepper.clone();
                let color = Prop::from_environment(move |environment: &EnvironmentValues| {
                    environment.color(if enabled.is_enabled() {
                        ThemeColor::Primary
                    } else {
                        ThemeColor::Tertiary
                    })
                });

                HStack::new()
                    .alignment(VerticalAlignment::Center)
                    .spacing(12.0)
                    .child(label.foreground_style(color))
                    .child(Spacer::new())
                    .child(buttons)
                    .into_view()
            }
            None => buttons,
        }
    }
}
