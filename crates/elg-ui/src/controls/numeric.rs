//! The numbers that controls edit, whatever their type, and range/step bounds and stepper accessibility helpers for
//! [`Stepper`](crate::Stepper) and [`NumberInput`](crate::NumberInput).

use crate::accessibility::{AccessRole, AccessibilityActionKind, AccessibilitySpec};
use crate::controls::control::IntoBinding;
use crate::environment::prop::Number;
use elg_reactive::{Binding, Computed, State, untrack};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// A number of any type that a control edits, as one of `f64`. It holds the binding of the app, as one that converts would
/// have to be made in the scope of the control.
#[derive(Clone)]
pub struct NumberBinding {
    numbers: Rc<dyn Numbers<f64>>,
    is_whole: bool,
    has_negatives: bool,
}

impl NumberBinding {
    fn new<T: Number + 'static>(binding: Binding<T>) -> Self {
        Self {
            numbers: Rc::new(binding),
            is_whole: T::IS_WHOLE,
            has_negatives: T::from_f64(-1.0).to_f64() < 0.0,
        }
    }

    /// The number now. A tracked read.
    pub(crate) fn get(&self) -> f64 {
        self.numbers.read()
    }

    /// Sets it to what its type holds that is nearest to `number`; what is not a finite number is left out.
    pub(crate) fn set(&self, number: f64) {
        if number.is_finite() {
            self.numbers.write(number);
        }
    }

    pub(crate) fn is_whole(&self) -> bool {
        self.is_whole
    }

    /// `min`, or 0 where it is below that and the type of the number has no negative ones.
    pub(crate) fn least(&self, min: f64) -> f64 {
        if self.has_negatives {
            min
        } else {
            min.max(0.0)
        }
    }
}

/// The two ends of a range of numbers of any type that a control edits.
#[derive(Clone)]
pub struct NumberRangeBinding {
    ends: Rc<dyn Numbers<(f64, f64)>>,
    is_whole: bool,
}

impl NumberRangeBinding {
    fn new<R: NumberRange>(binding: Binding<R>) -> Self {
        Self {
            ends: Rc::new(RangeEnds(binding)),
            is_whole: R::Number::IS_WHOLE,
        }
    }

    pub(crate) fn get(&self) -> (f64, f64) {
        self.ends.read()
    }

    pub(crate) fn set(&self, ends: (f64, f64)) {
        self.ends.write(ends);
    }

    pub(crate) fn is_whole(&self) -> bool {
        self.is_whole
    }
}

/// A binding whose type is not known any more.
trait Numbers<N> {
    fn read(&self) -> N;
    fn write(&self, numbers: N);
}

impl<T: Number + 'static> Numbers<f64> for Binding<T> {
    fn read(&self) -> f64 {
        self.get().to_f64()
    }

    fn write(&self, number: f64) {
        self.set(T::from_f64(number));
    }
}

struct RangeEnds<R: 'static>(Binding<R>);

impl<R: NumberRange> Numbers<(f64, f64)> for RangeEnds<R> {
    fn read(&self) -> (f64, f64) {
        let (low, high) = self.0.get().ends();

        (low.to_f64(), high.to_f64())
    }

    fn write(&self, (low, high): (f64, f64)) {
        self.0
            .set(R::between(Number::from_f64(low), Number::from_f64(high)));
    }
}

/// What holds the two ends of a range: a `RangeInclusive`, or a pair of the lowest and the highest.
pub trait NumberRange: Clone + 'static {
    type Number: Number;

    fn between(low: Self::Number, high: Self::Number) -> Self;
    fn ends(&self) -> (Self::Number, Self::Number);
}

impl<T: Number + 'static> NumberRange for RangeInclusive<T> {
    type Number = T;

    fn between(low: T, high: T) -> Self {
        low..=high
    }

    fn ends(&self) -> (T, T) {
        (*self.start(), *self.end())
    }
}

impl<T: Number + 'static> NumberRange for (T, T) {
    type Number = T;

    fn between(low: T, high: T) -> Self {
        (low, high)
    }

    fn ends(&self) -> (T, T) {
        *self
    }
}

/// What a control that edits a number takes: a state or a binding of a number of any type, or a computed one or a closure,
/// which it only shows.
pub trait IntoNumberBinding {
    fn into_number_binding(self) -> NumberBinding;
}

/// What a control that edits a range takes: a state or a binding of a [`NumberRange`] of numbers of any type, or a computed
/// one or a closure, which it only shows.
pub trait IntoNumberRangeBinding {
    fn into_number_range_binding(self) -> NumberRangeBinding;
}

macro_rules! number_bindings {
    ($($holder:ident: $($bound:ident)*),*) => {$(
        impl<T: Number + $($bound +)* 'static> IntoNumberBinding for $holder<T> {
            fn into_number_binding(self) -> NumberBinding {
                NumberBinding::new(IntoBinding::<T>::into_binding(self))
            }
        }

        impl<R: NumberRange + $($bound)*> IntoNumberRangeBinding for $holder<R> {
            fn into_number_range_binding(self) -> NumberRangeBinding {
                NumberRangeBinding::new(IntoBinding::<R>::into_binding(self))
            }
        }
    )*};
}

number_bindings!(State: PartialEq, Binding:, Computed:);

impl<T: Number + 'static, F: Fn() -> T + 'static> IntoNumberBinding for F {
    fn into_number_binding(self) -> NumberBinding {
        NumberBinding::new(self.into_binding())
    }
}

impl<R: NumberRange, F: Fn() -> R + 'static> IntoNumberRangeBinding for F {
    fn into_number_range_binding(self) -> NumberRangeBinding {
        NumberRangeBinding::new(self.into_binding())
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
    /// Normalizes non-finite endpoints, inverted ranges, non-positive steps, and wrap eligibility, for what `number` holds:
    /// one that has no negatives goes from 0 on, and a whole one goes in whole steps.
    pub(crate) fn sanitized(self, number: &NumberBinding) -> Self {
        let least = |bound: f64| number.least(bound);
        let min = Some(least(self.min.unwrap_or(f64::NEG_INFINITY))).filter(|v| v.is_finite());
        let max = self.max.filter(|v| v.is_finite()).map(least);
        let (min, max) = match (min, max) {
            (Some(lo), Some(hi)) if lo > hi => (Some(hi), Some(lo)),
            other => other,
        };
        let step = if self.step.is_finite() && self.step > 0.0 {
            self.step
        } else {
            1.0
        };
        let step = if number.is_whole() {
            step.round().max(1.0)
        } else {
            step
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
