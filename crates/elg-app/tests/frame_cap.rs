//! A window that is only changed (it does not animate) is built a frame no oftener than its screen
//! refreshes, whatever the rate of what changes it.

mod common;

use common::*;
use elg_app::WindowDesc;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[test]
fn a_window_that_is_changed_at_every_turn_is_built_about_once_for_each_refresh() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let seen = Rc::new(Seen::default());
    let started: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    let marker = started.clone();
    let mut width = 60;

    h.app.window(
        WindowDesc::new("capped").size(60, 40),
        Counting::new(seen.clone(), move |_, _| {
            // A screen of 60 Hz, as the app is told when it builds this frame.
            let window = control.created.borrow()[0].0;

            control.log(window).refresh_millihertz.set(Some(60_000));

            let first = marker.get().get_or_insert_with(Instant::now).to_owned();

            marker.set(Some(first));

            if first.elapsed() > Duration::from_millis(400) {
                handle.quit();
            } else {
                // Another size, as a pointer that reports a thousand times a second makes another
                // change before each frame is built.
                width += 1;

                control.resize(window, (width, 40));
            }

            false
        }),
    );

    h.run().expect("the run ends well");

    let built = seen.frames.borrow().len();

    // At 60 Hz, about 27 frames fit in 400 ms. Not capped, each turn builds one: hundreds.
    assert!(built >= 5, "{built} frames");
    assert!(built <= 45, "{built} frames in 400 ms");
}

#[test]
fn a_window_that_animates_with_nothing_to_draw_is_built_about_once_for_each_refresh() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let seen = Rc::new(Seen::default());
    let started: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    let marker = started.clone();

    h.app.window(
        WindowDesc::new("animated").size(60, 40),
        Counting::new(seen.clone(), move |_, _| {
            let window = control.created.borrow()[0].0;

            control.log(window).refresh_millihertz.set(Some(60_000));

            let first = marker.get().unwrap_or_else(Instant::now);

            marker.set(Some(first));

            if first.elapsed() > Duration::from_millis(400) {
                handle.quit();
            }

            // It says it animates, as a transition that does not end does, at every frame.
            true
        }),
    );

    h.run().expect("the run ends well");

    let built = seen.frames.borrow().len();

    assert!(built >= 5, "{built} frames");
    assert!(built <= 45, "{built} frames in 400 ms");
}
