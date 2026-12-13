//! `on_appear` and `on_disappear`: when a view got to appear and when it is gone.

mod common;

use common::Window;
use elg_reactive::{State, every, flush_effects, run_due_timers, run_lifecycle_actions};
use elg_ui::{If, LifecycleExt, Rectangle, ShapeExt};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<&'static str>>>;

fn noted(log: &Log, what: &'static str) -> impl FnMut() + 'static {
    let log = log.clone();

    move || log.borrow_mut().push(what)
}

#[test]
fn a_view_appears_after_the_update_that_added_it_and_once() {
    let log = Log::default();
    let _window = Window::fill(
        Rectangle
            .fill(elg_paint::Color::BLACK)
            .on_appear(noted(&log, "appear")),
    );

    // Not while the view is being built.
    assert!(log.borrow().is_empty());
    assert!(run_lifecycle_actions());
    assert_eq!(*log.borrow(), ["appear"]);
    assert!(!run_lifecycle_actions());
}

#[test]
fn a_view_that_is_gone_disappears_after_the_update_and_only_if_it_appeared() {
    let log = Log::default();
    let shown = State::new(true);
    let _window = Window::fill(If::new(
        shown,
        Rectangle
            .fill(elg_paint::Color::BLACK)
            .on_appear(noted(&log, "appear"))
            .on_disappear(noted(&log, "gone")),
    ));

    run_lifecycle_actions();
    shown.set(false);
    flush_effects();

    // Queued, and not run while the branch is taken down.
    assert_eq!(*log.borrow(), ["appear"]);

    run_lifecycle_actions();

    assert_eq!(*log.borrow(), ["appear", "gone"]);

    // Shown and removed again before it got to appear: neither runs.
    log.borrow_mut().clear();
    shown.set(true);
    flush_effects();
    shown.set(false);
    flush_effects();
    run_lifecycle_actions();

    assert!(log.borrow().is_empty());
}

#[test]
fn a_timer_started_in_on_appear_stops_with_the_view() {
    let ticks = Rc::new(Cell::new(0));
    let counted = ticks.clone();
    let shown = State::new(true);
    let _window = Window::fill(If::new(
        shown,
        Rectangle.fill(elg_paint::Color::BLACK).on_appear(move || {
            let counted = counted.clone();

            // Kept by the scope of the view, which ends it.
            std::mem::forget(every(0.5, move || counted.set(counted.get() + 1)));
        }),
    ));

    run_lifecycle_actions();
    run_due_timers(elg_core::seconds_now() + 0.6);

    assert_eq!(ticks.get(), 1);

    shown.set(false);
    flush_effects();
    run_due_timers(elg_core::seconds_now() + 5.0);

    assert_eq!(ticks.get(), 1, "the timer ended with the view");
}
