//! The stepper: discrete increment and decrement buttons bound to a numeric value, with optional
//! label, range clamping, wrap-around, and keyboard support.

use crate::controls::button::{Button, ButtonConfiguration, ButtonStyle, IntoLabel};
use crate::controls::control::{IntoBinding, enabled_cursor, enabled_foreground};
use crate::controls::numeric::{
    NumericBounds, NumericValue, StepperAccessHooks, StepperAccessSnapshot, stepper_accessibility,
};
use crate::environment::EnvironmentValues;
use crate::environment::prop::{Number, Prop};
use crate::events::KeyKind;
use crate::events::event_element::DisabledKey;
use crate::events::handlers::EventExt;
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::shapes::{Rectangle, Shape, ShapeExt};
use crate::layout::modifiers::ViewExt;
use crate::stacks::{HStack, Spacer};
use crate::styles::theme::ThemeColor;
use crate::text::Text;
use crate::text::font::{Font, FontExt, Weight};
use crate::tree::ElementId;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::VerticalAlignment;
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::{State, untrack};
use std::cell::{Cell, RefCell};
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

crate::environment::define_style_key! {
    any = AnyStepperStyle,
    key = StepperStyleKey,
    trait = StepperStyle,
    name = "elg.stepper_style",
    default = DefaultStepperStyle,
    any_doc = "A style of steppers as the environment holds it.",
    key_doc = "The style of the steppers below, which is read when a stepper is made.",
}

/// A discrete increment/decrement control bound to a numeric value.
pub struct Stepper {
    label: Option<View>,
    value: NumericValue,
    bounds: NumericBounds,
    style: Option<AnyStepperStyle>,
}

#[crate::dot_helpers]
impl Stepper {
    /// A stepper editing a `f64` binding without a label.
    pub fn new(value: impl IntoBinding<f64>) -> Self {
        Self {
            label: None,
            value: NumericValue::F64(value.into_binding()),
            bounds: NumericBounds::default(),
            style: None,
        }
    }

    /// A stepper editing an `f32` binding.
    pub fn float(value: impl IntoBinding<f32>) -> Self {
        Self {
            label: None,
            value: NumericValue::F32(value.into_binding()),
            bounds: NumericBounds::default(),
            style: None,
        }
    }

    /// A stepper editing an `i32` binding.
    pub fn integer(value: impl IntoBinding<i32>) -> Self {
        Self {
            label: None,
            value: NumericValue::I32(value.into_binding()),
            bounds: NumericBounds::default(),
            style: None,
        }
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

    /// Overrides the style of this stepper.
    pub fn style(mut self, style: impl StepperStyle) -> Self {
        self.style = Some(AnyStepperStyle::new(style));

        self
    }
}

impl IntoView for Stepper {
    fn into_view(self) -> View {
        View::new(StepperNode {
            label: self.label,
            value: self.value,
            bounds: self.bounds.sanitized(),
            style: self.style,
        })
    }
}

struct StepperShared {
    value: Cell<NumericValue>,
    bounds: Cell<NumericBounds>,
    environment: RefCell<EnvironmentValues>,
    version: State<u64>,
    label_slot: Option<ViewSlot>,
}

impl StepperShared {
    fn disabled(&self) -> bool {
        self.version.get();

        let env = self.environment.borrow().clone();

        env.get::<DisabledKey>()
    }

    fn value_get(&self) -> f64 {
        self.version.get();

        self.value.get().get()
    }

    fn bounds(&self) -> NumericBounds {
        self.version.get();

        self.bounds.get()
    }
}

struct StepperNode {
    label: Option<View>,
    value: NumericValue,
    bounds: NumericBounds,
    style: Option<AnyStepperStyle>,
}

impl ViewNode for StepperNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<StepperStyleKey>()));
        let environment = context.environment().clone();
        let shared = Rc::new(StepperShared {
            value: Cell::new(self.value),
            bounds: Cell::new(self.bounds),
            environment: RefCell::new(environment),
            version: State::new(0),
            label_slot: self
                .label
                .as_ref()
                .map(|label| ViewSlot::new(label.clone())),
        });

        let enabled: Rc<dyn Fn() -> bool> = {
            let shared = shared.clone();
            Rc::new(move || !shared.disabled())
        };
        let can_increment: Rc<dyn Fn() -> bool> = {
            let shared = shared.clone();
            Rc::new(move || !shared.disabled() && shared.bounds().can_increment(shared.value_get()))
        };
        let can_decrement: Rc<dyn Fn() -> bool> = {
            let shared = shared.clone();
            Rc::new(move || !shared.disabled() && shared.bounds().can_decrement(shared.value_get()))
        };
        let increment: Rc<dyn Fn()> = {
            let shared = shared.clone();
            Rc::new(move || {
                if !untrack(|| shared.disabled()) {
                    let bounds = shared.bounds.get();
                    let value = shared.value.get();
                    let current = untrack(|| value.get());

                    if bounds.can_increment(current) {
                        value.set(bounds.step_up(current));
                    }
                }
            })
        };
        let decrement: Rc<dyn Fn()> = {
            let shared = shared.clone();
            Rc::new(move || {
                if !untrack(|| shared.disabled()) {
                    let bounds = shared.bounds.get();
                    let value = shared.value.get();
                    let current = untrack(|| value.get());

                    if bounds.can_decrement(current) {
                        value.set(bounds.step_down(current));
                    }
                }
            })
        };

        let config = StepperConfiguration {
            label: shared.label_slot.as_ref().map(ViewSlot::view),
            increment: increment.clone(),
            decrement: decrement.clone(),
            can_increment,
            can_decrement,
            enabled,
        };

        let key_shared = shared.clone();
        let body = style.0.make_body(config).on_key(move |event| {
            if event.kind != KeyKind::Down {
                return false;
            }

            let bounds = key_shared.bounds.get();
            let value = key_shared.value.get();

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

        let element = body.lower(context);
        let snap_shared = shared.clone();
        let set_shared = shared.clone();
        let spec = stepper_accessibility(StepperAccessHooks {
            snapshot: Rc::new(move || {
                let bounds = snap_shared.bounds();

                StepperAccessSnapshot {
                    value: snap_shared.value_get(),
                    minimum: bounds.min,
                    maximum: bounds.max,
                    step: bounds.step,
                    disabled: snap_shared.disabled(),
                }
            }),
            on_increment: increment,
            on_decrement: decrement,
            on_set_numeric: Rc::new(move |number| {
                if number.is_finite() {
                    let bounds = set_shared.bounds.get();
                    set_shared.value.get().set(bounds.clamp(number));
                }
            }),
        });

        let id = crate::accessibility::wrap_element(context, element, spec);

        context.tree().keep_binding(id, "stepper_shared", shared);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<StepperNode>())
        else {
            return false;
        };

        if self.label.is_some() != old.label.is_some() {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "stepper_shared")
            .and_then(|entry| entry.downcast::<StepperShared>().ok())
        else {
            return false;
        };

        shared.value.set(self.value);
        shared.bounds.set(self.bounds);
        *shared.environment.borrow_mut() = context.environment().clone();

        if let (Some(slot), Some(label)) = (&shared.label_slot, &self.label) {
            slot.update(label);
        }

        shared.version.set(shared.version.peek() + 1);

        true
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

        let foreground = enabled_foreground(self.active.clone());
        let cursor = enabled_cursor(self.active.clone());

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
            .style(StepButtonStyle { active: dec_active });

        let inc_cfg = stepper.clone();
        let inc_active: Rc<dyn Fn() -> bool> = {
            let cfg = stepper.clone();
            Rc::new(move || cfg.can_increment())
        };
        let inc_button = Button::new(Text::new("+"), move || inc_cfg.increment())
            .style(StepButtonStyle { active: inc_active });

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
                let color = enabled_foreground(Rc::new(move || enabled.is_enabled()));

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
