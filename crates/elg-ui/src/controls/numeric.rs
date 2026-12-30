//! Shared numeric binding adapters, range/step bounds, and stepper accessibility helpers for
//! [`Stepper`](crate::Stepper) and [`NumberInput`](crate::NumberInput).

use crate::accessibility::{AccessRole, AccessibilityActionKind, AccessibilitySpec};
use elg_reactive::{Binding, untrack};
use std::rc::Rc;

/// Deferred numeric binding so `f32`/`i32` adapters are allocated inside the mounted scope on
/// `lower` rather than eagerly in view constructors.
#[derive(Clone, Copy)]
pub(crate) enum NumericValue {
    F64(Binding<f64>),
    F32(Binding<f32>),
    I32(Binding<i32>),
}

impl NumericValue {
    /// Reads the current numeric value as `f64` (tracked).
    pub(crate) fn get(self) -> f64 {
        match self {
            Self::F64(binding) => binding.get(),
            Self::F32(binding) => f64::from(binding.get()),
            Self::I32(binding) => f64::from(binding.get()),
        }
    }

    /// Writes `number` to the underlying binding with finite-checked, range-clamped conversion.
    pub(crate) fn set(self, number: f64) {
        if !number.is_finite() {
            return;
        }

        match self {
            Self::F64(binding) => binding.set(number),
            Self::F32(binding) => {
                binding.set(number.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32);
            }
            Self::I32(binding) => {
                binding.set(
                    number
                        .round()
                        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
                );
            }
        }
    }
}

/// Optional min/max bounds, positive step size, and optional wrap behavior for numeric steppers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NumericBounds {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
    pub wrap: bool,
}

impl Default for NumericBounds {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
            step: 1.0,
            wrap: false,
        }
    }
}

impl NumericBounds {
    /// Normalizes non-finite endpoints, inverted ranges, non-positive steps, and wrap eligibility.
    pub(crate) fn sanitized(self) -> Self {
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

    pub(crate) fn clamp(self, value: f64) -> f64 {
        let mut v = if value.is_finite() { value } else { 0.0 };

        if let Some(min) = self.min {
            v = v.max(min);
        }

        if let Some(max) = self.max {
            v = v.min(max);
        }

        v
    }

    pub(crate) fn can_increment(self, current: f64) -> bool {
        if self.wrap {
            return true;
        }

        match self.max {
            Some(max) => !current.is_finite() || current < max - 1e-9,
            None => true,
        }
    }

    pub(crate) fn can_decrement(self, current: f64) -> bool {
        if self.wrap {
            return true;
        }

        match self.min {
            Some(min) => !current.is_finite() || current > min + 1e-9,
            None => true,
        }
    }

    pub(crate) fn step_up(self, current: f64) -> f64 {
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

    pub(crate) fn step_down(self, current: f64) -> f64 {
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

/// Snapshot of numeric state exposed to assistive technology for stepper controls.
pub(crate) struct StepperAccessSnapshot {
    /// None where it stands for several numbers that differ, which can be set and not stepped.
    pub value: Option<f64>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub step: f64,
    pub disabled: bool,
}

/// Callbacks driving [`AccessRole::Stepper`] accessibility info and actions.
pub(crate) struct StepperAccessHooks {
    pub snapshot: Rc<dyn Fn() -> StepperAccessSnapshot>,
    pub on_increment: Rc<dyn Fn()>,
    pub on_decrement: Rc<dyn Fn()>,
    pub on_set_numeric: Rc<dyn Fn(f64)>,
}

/// Builds an [`AccessibilitySpec`] with `AccessRole::Stepper`, numeric range metadata, and
/// `Increment` / `Decrement` / `SetNumeric` action handlers.
pub(crate) fn stepper_accessibility(hooks: StepperAccessHooks) -> AccessibilitySpec {
    let describe_snapshot = hooks.snapshot.clone();
    let act_snapshot = hooks.snapshot;
    let on_increment = hooks.on_increment;
    let on_decrement = hooks.on_decrement;
    let on_set_numeric = hooks.on_set_numeric;

    AccessibilitySpec {
        describe: Some(Rc::new(move |info| {
            untrack(|| {
                let state = describe_snapshot();

                info.role = AccessRole::Stepper;
                info.numeric = state.value;
                info.minimum = state.minimum.filter(|min| min.is_finite());
                info.maximum = state.maximum.filter(|max| max.is_finite());
                info.step = Some(state.step);
                info.disabled = state.disabled;
                info.can_adjust = !state.disabled && state.value.is_some();
                info.can_set_value = !state.disabled;
            });
        })),
        perform: Some(Rc::new(move |action| {
            if untrack(|| act_snapshot().disabled) {
                return None;
            }

            let number = action.number;

            match action.kind {
                AccessibilityActionKind::Increment => {
                    let act = on_increment.clone();

                    Some(Box::new(move || act()) as Box<dyn FnOnce()>)
                }
                AccessibilityActionKind::Decrement => {
                    let act = on_decrement.clone();

                    Some(Box::new(move || act()) as Box<dyn FnOnce()>)
                }
                AccessibilityActionKind::SetNumeric => {
                    let act = on_set_numeric.clone();

                    Some(Box::new(move || act(number)) as Box<dyn FnOnce()>)
                }
                _ => None,
            }
        })),
        ..AccessibilitySpec::default()
    }
}
