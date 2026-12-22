//! Timers and lifecycle actions.
//!
//! The host calls [`run_due_timers`] and [`run_lifecycle_actions`] at its timer pass. A timer
//! started while a scope is current ends with that scope; one started outside any scope runs
//! until it is cancelled or finishes.

use crate::scope::current_scope;
use elg_core::{
    AppCode, AppException, report_app_exception, reporting_app_errors, run_app_code, seconds_now,
    throw_usage,
};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::{Rc, Weak};

/// The shortest interval `every` accepts, in seconds.
const MIN_INTERVAL: f64 = 0.001;

struct TimerState {
    due: Cell<f64>,
    /// Zero for a timer that runs once.
    interval: f64,
    action: RefCell<Option<Box<dyn FnMut()>>>,
    done: Cell<bool>,
}

impl TimerState {
    fn cancel(&self) {
        self.done.set(true);
        // Drop the captured closure outside any borrow (safe even if called from inside the
        // timer's own action because `run_due_timers` takes `action` out before invoking it).
        let _action = self.action.borrow_mut().take();
    }
}

pub(crate) struct TimerStop(Weak<TimerState>);

impl TimerStop {
    pub(crate) fn is_dead(&self) -> bool {
        self.0.upgrade().is_none_or(|state| state.done.get())
    }

    pub(crate) fn stop(self) {
        if let Some(state) = self.0.upgrade() {
            state.cancel();
        }
    }
}

thread_local! {
    static TIMERS: RefCell<Vec<Rc<TimerState>>> = const { RefCell::new(Vec::new()) };
    static LIFECYCLE: RefCell<VecDeque<Box<dyn FnOnce()>>> = const { RefCell::new(VecDeque::new()) };
}

/// A handle to a started timer. Dropping it does not cancel the timer.
#[derive(Clone, Default)]
pub struct Timer {
    state: Option<Rc<TimerState>>,
}

impl Timer {
    /// Stops the timer. Does nothing if it already stopped.
    pub fn cancel(&self) {
        if let Some(state) = &self.state {
            state.cancel();
        }
    }

    /// Whether the timer can still run.
    pub fn active(&self) -> bool {
        self.state.as_ref().is_some_and(|state| !state.done.get())
    }
}

fn start(delay: f64, interval: f64, action: impl FnMut() + 'static) -> Timer {
    let state = Rc::new(TimerState {
        due: Cell::new(seconds_now() + delay.max(0.0)),
        interval,
        action: RefCell::new(Some(Box::new(action))),
        done: Cell::new(false),
    });
    if let Some(scope) = current_scope() {
        scope.add_timer_stop(TimerStop(Rc::downgrade(&state)));
    }
    TIMERS.with(|timers| timers.borrow_mut().push(state.clone()));
    Timer { state: Some(state) }
}

/// Runs `action` once, `seconds` from now, at the first timer pass at or after that time. A delay
/// of zero or less runs it at the next pass; an infinite delay never runs it, and the timer stays
/// active. Panics with a usage error for NaN, without starting a timer.
pub fn after(seconds: f64, action: impl FnMut() + 'static) -> Timer {
    if seconds.is_nan() {
        throw_usage("after(): the delay is NaN");
    }
    start(seconds, 0.0, action)
}

/// Runs `action` every `seconds`. A pass that finds several runs due runs the action once.
/// Intervals under one millisecond count as one millisecond; an infinite interval never runs the
/// action. Panics with a usage error for NaN, without starting a timer.
pub fn every(seconds: f64, action: impl FnMut() + 'static) -> Timer {
    if seconds.is_nan() {
        throw_usage("every(): the interval is NaN");
    }
    let interval = seconds.max(MIN_INTERVAL);
    start(interval, interval, action)
}

/// The earliest time a timer is due, if any timer has a finite one.
pub fn next_timer_due() -> Option<f64> {
    TIMERS.with(|timers| {
        timers
            .borrow()
            .iter()
            .filter(|t| !t.done.get() && t.due.get().is_finite())
            .map(|t| t.due.get())
            .min_by(f64::total_cmp)
    })
}

/// Stops every timer.
pub fn cancel_all_timers() {
    for timer in TIMERS.with(|timers| std::mem::take(&mut *timers.borrow_mut())) {
        timer.cancel();
    }
}

/// Runs the timers that are due at `now`, earliest first. Returns whether any ran.
///
/// A repeating timer is rescheduled before its action runs, so it stays scheduled if the action
/// panics. Timers started by an action wait for the next pass.
pub fn run_due_timers(now: f64) -> bool {
    elg_core::elg_zone!("timers");

    if !now.is_finite() {
        return false;
    }

    let needs_work = TIMERS.with(|timers| {
        timers
            .borrow()
            .iter()
            .any(|t| t.done.get() || (t.due.get().is_finite() && t.due.get() <= now))
    });
    if !needs_work {
        return false;
    }

    let (finished, due): (Vec<Rc<TimerState>>, Vec<Rc<TimerState>>) = TIMERS.with(|timers| {
        let (finished, live): (Vec<_>, Vec<_>) = std::mem::take(&mut *timers.borrow_mut())
            .into_iter()
            .partition(|t| t.done.get());
        let mut due: Vec<_> = live
            .iter()
            .filter(|t| t.due.get().is_finite() && t.due.get() <= now)
            .cloned()
            .collect();
        due.sort_by(|a, b| a.due.get().total_cmp(&b.due.get()));
        *timers.borrow_mut() = live;
        (finished, due)
    });
    // A finished timer's action may start timers when it drops, so drop it outside the borrow.
    drop(finished);
    let mut ran = false;
    for timer in &due {
        if timer.done.get() {
            continue;
        }
        let Some(mut action) = timer.action.borrow_mut().take() else {
            continue;
        };
        if timer.interval > 0.0 {
            let missed = ((now - timer.due.get()) / timer.interval).floor().max(0.0) + 1.0;
            timer.due.set(timer.due.get() + timer.interval * missed);
        } else {
            timer.done.set(true);
        }
        ran = true;
        let result = catch_unwind(AssertUnwindSafe(&mut action));
        if !timer.done.get() {
            let _old = timer.action.replace(Some(action));
        }
        if let Err(payload) = result {
            report_app_exception(AppException::new(payload), AppCode::Timer);
        }
    }
    ran
}

/// Queues an `on_appear` or `on_disappear` action for the next [`run_lifecycle_actions`].
pub fn queue_lifecycle_action(action: impl FnOnce() + 'static) {
    LIFECYCLE.with(|queue| queue.borrow_mut().push_back(Box::new(action)));
}

/// Whether any lifecycle action is queued.
pub fn has_lifecycle_actions() -> bool {
    LIFECYCLE.with(|queue| !queue.borrow().is_empty())
}

/// Drops the queued lifecycle actions unrun.
pub fn clear_lifecycle_actions() {
    LIFECYCLE.with(|queue| queue.borrow_mut().clear());
}

/// Maximum lifecycle actions drained in one `run_lifecycle_actions` call before breaking a cycle.
const MAX_LIFECYCLE_RUNS: usize = 100_000;

/// Runs the queued lifecycle actions, including ones that actions queue. Returns whether any ran.
///
/// While an app runs, an action that panics is reported and the rest still run. Otherwise the
/// rest go back to the front of the queue and the panic propagates.
pub fn run_lifecycle_actions() -> bool {
    let mut ran = false;
    let mut count = 0_usize;
    loop {
        let mut actions = LIFECYCLE.with(|queue| std::mem::take(&mut *queue.borrow_mut()));
        if actions.is_empty() {
            return ran;
        }
        ran = true;
        while let Some(action) = actions.pop_front() {
            if count >= MAX_LIFECYCLE_RUNS {
                LIFECYCLE.with(|queue| queue.borrow_mut().clear());
                drop(actions);
                throw_usage(
                    "lifecycle actions queued each other more than 100,000 times in one pass (cycle)",
                );
            }
            count += 1;
            if reporting_app_errors() {
                run_app_code(AppCode::LifecycleAction, action);
            } else if let Err(payload) = catch_unwind(AssertUnwindSafe(action)) {
                LIFECYCLE.with(|queue| {
                    let mut queue = queue.borrow_mut();
                    for action in actions.into_iter().rev() {
                        queue.push_front(action);
                    }
                });
                resume_unwind(payload);
            }
        }
    }
}
