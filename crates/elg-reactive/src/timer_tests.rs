use crate::*;
use elg_core::{set_time_override, throw_usage};
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

fn counter() -> (Rc<Cell<u32>>, impl FnMut() + 'static) {
    let count = Rc::new(Cell::new(0));
    let handle = count.clone();
    (count, move || handle.set(handle.get() + 1))
}

fn at(seconds: f64) {
    set_time_override(Some(seconds));
}

#[test]
fn a_delay_runs_once_at_the_first_pass_at_or_after_its_time() {
    at(10.0);
    let (count, action) = counter();
    let timer = after(2.0, action);
    assert!(!run_due_timers(11.9));
    assert!(timer.active());
    assert!(run_due_timers(12.0));
    assert_eq!(count.get(), 1);
    assert!(!timer.active());
    assert!(!run_due_timers(20.0));
}

#[test]
fn zero_and_negative_delays_run_at_the_next_pass() {
    at(5.0);
    let (count, action) = counter();
    after(0.0, action);
    let (negative, action) = counter();
    after(f64::NEG_INFINITY, action);
    assert!(run_due_timers(5.0));
    assert_eq!((count.get(), negative.get()), (1, 1));
}

#[test]
fn an_infinite_delay_never_runs_but_stays_active_until_cancelled() {
    at(0.0);
    let (count, action) = counter();
    let timer = after(f64::INFINITY, action);
    assert!(!run_due_timers(1e300));
    assert!(timer.active());
    assert_eq!(next_timer_due(), None);
    timer.cancel();
    assert!(!timer.active());
    assert_eq!(count.get(), 0);
}

#[test]
fn nan_is_a_usage_error_and_starts_no_timer() {
    at(0.0);
    for result in [
        catch_unwind(|| after(f64::NAN, || {})),
        catch_unwind(|| every(f64::NAN, || {})),
    ] {
        assert!(result.is_err());
    }
    assert_eq!(next_timer_due(), None);
}

#[test]
fn an_interval_runs_once_for_the_times_a_pass_missed() {
    at(0.0);
    let (count, action) = counter();
    let timer = every(1.0, action);
    run_due_timers(1.0);
    assert_eq!(count.get(), 1);
    run_due_timers(5.5);
    assert_eq!(count.get(), 2, "four missed runs counted once");
    assert_eq!(next_timer_due(), Some(6.0));
    timer.cancel();
}

#[test]
fn short_intervals_count_as_a_millisecond() {
    at(0.0);
    for interval in [0.0, -3.0, f64::NEG_INFINITY, 0.0001] {
        let (count, action) = counter();
        let timer = every(interval, action);
        run_due_timers(0.0009);
        assert_eq!(count.get(), 0, "{interval}");
        run_due_timers(0.001);
        assert_eq!(count.get(), 1, "{interval}");
        timer.cancel();
    }
}

#[test]
fn a_timer_that_ends_with_its_scope_stops() {
    at(0.0);
    let scope = Scope::new();
    let (count, action) = counter();
    let timer = scope.run(|| every(1.0, action));
    drop(scope);
    assert!(!timer.active());
    run_due_timers(10.0);
    assert_eq!(count.get(), 0);
}

#[test]
fn a_scope_stops_its_timers_before_it_runs_its_cleanups() {
    at(0.0);
    let scope = Scope::new();
    let timer = scope.run(|| every(1.0, || {}));
    let seen = Rc::new(Cell::new(None));
    let (handle, slot) = (timer.clone(), seen.clone());
    scope.on_end(move || slot.set(Some(handle.active())));
    drop(scope);
    assert_eq!(seen.get(), Some(false));
}

#[test]
fn an_action_can_cancel_its_own_timer_and_timers_it_starts_wait_for_the_next_pass() {
    at(0.0);
    let (count, mut action) = counter();
    let own: Rc<RefCell<Option<Timer>>> = Rc::default();
    let handle = own.clone();
    let started = Rc::new(Cell::new(0));
    let inner = started.clone();
    let timer = every(1.0, move || {
        action();
        handle.borrow().as_ref().unwrap().cancel();
        let inner = inner.clone();
        after(0.0, move || inner.set(inner.get() + 1));
    });
    *own.borrow_mut() = Some(timer.clone());
    run_due_timers(1.0);
    assert_eq!((count.get(), started.get()), (1, 0));
    run_due_timers(1.0);
    assert_eq!(started.get(), 1);
    run_due_timers(5.0);
    assert_eq!(count.get(), 1);
}

#[test]
fn a_repeating_timer_whose_action_throws_stays_scheduled() {
    at(0.0);
    let runs = Rc::new(Cell::new(0));
    let handle = runs.clone();
    let timer = every(1.0, move || {
        handle.set(handle.get() + 1);
        throw_usage("boom");
    });
    assert!(catch_unwind(AssertUnwindSafe(|| run_due_timers(1.0))).is_err());
    assert!(timer.active());
    assert!(catch_unwind(AssertUnwindSafe(|| run_due_timers(2.0))).is_err());
    assert_eq!(runs.get(), 2);
    timer.cancel();
}

#[test]
fn lifecycle_actions_run_in_order_including_ones_they_queue() {
    let seen: Rc<RefCell<Vec<&str>>> = Rc::default();
    let (a, b, c) = (seen.clone(), seen.clone(), seen.clone());
    queue_lifecycle_action(move || {
        a.borrow_mut().push("first");
        let c = c.clone();
        queue_lifecycle_action(move || c.borrow_mut().push("queued by first"));
    });
    queue_lifecycle_action(move || b.borrow_mut().push("second"));
    assert!(run_lifecycle_actions());
    assert_eq!(*seen.borrow(), ["first", "second", "queued by first"]);
    assert!(!run_lifecycle_actions());
}

#[test]
fn outside_a_run_a_throwing_lifecycle_action_leaves_the_rest_queued_in_order() {
    let seen: Rc<RefCell<Vec<&str>>> = Rc::default();
    let (a, b) = (seen.clone(), seen.clone());
    queue_lifecycle_action(|| throw_usage("boom"));
    queue_lifecycle_action(move || a.borrow_mut().push("one"));
    queue_lifecycle_action(move || b.borrow_mut().push("two"));
    assert!(catch_unwind(run_lifecycle_actions).is_err());
    assert!(has_lifecycle_actions());
    run_lifecycle_actions();
    assert_eq!(*seen.borrow(), ["one", "two"]);
}
