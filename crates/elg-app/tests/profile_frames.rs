//! A frame of the profiler is a turn of the loop, not a window: with two windows, a turn that builds both
//! has one frame. The profiler is the process's, so this test has a file of its own.

mod common;

use common::*;
use elg_app::WindowDesc;
use elg_core::profile::{Profiler, set_profiler};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counter {
    frames: AtomicUsize,
}

impl Profiler for Counter {
    fn zone_begin(&self, _: &'static str) {}

    fn zone_end(&self) {}

    fn plot(&self, _: &'static str, _: i64) {}

    fn frame_mark(&self) {
        self.frames.fetch_add(1, Ordering::Relaxed);
    }

    fn message(&self, _: &str) {}
}

static COUNTER: Counter = Counter {
    frames: AtomicUsize::new(0),
};

#[test]
fn two_windows_built_in_one_turn_are_one_frame_of_the_profiler() {
    if !have_gpu() {
        return;
    }

    set_profiler(&COUNTER);

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let first = Rc::new(Seen::default());
    let second = Rc::new(Seen::default());

    h.app.window(
        WindowDesc::new("a").size(60, 40),
        Counting::new(first.clone(), move |number, _| {
            if number >= 12 {
                handle.quit();
            }

            // Frames go on, a turn after a turn.
            true
        }),
    );
    h.app.window(
        WindowDesc::new("b").size(60, 40),
        Counting::new(second.clone(), |_, _| true),
    );

    h.run().expect("the run ends well");

    let built = first.frames.borrow().len() + second.frames.borrow().len();
    let marked = COUNTER.frames.load(Ordering::Relaxed);

    assert!(marked >= 5, "{marked} frames of the profiler");
    // Both windows are built in each turn: not a mark for each.
    assert!(
        marked * 3 <= built * 2,
        "{marked} frames of the profiler for {built} frames of windows"
    );
}
