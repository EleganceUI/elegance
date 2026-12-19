//! How far behind its window the image that was shown is: when the size of a window changes at every frame,
//! the image shown is of a size the window has already left, which the window system stretches; the
//! profiler is told how many pixels. And the age of a frame is noted with the profiler alone, with no
//! overlay on.
//!
//! This is a program of one test: it installs the profiler that the whole process has.

mod common;

use common::*;
use elg_app::WindowDesc;
use elg_core::profile::{Profiler, set_profiler};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What was plotted, with each value.
struct Plots(Mutex<Vec<(&'static str, i64)>>);

impl Profiler for Plots {
    fn zone_begin(&self, _: &'static str) {}

    fn zone_end(&self) {}

    fn plot(&self, name: &'static str, value: i64) {
        self.0.lock().unwrap().push((name, value));
    }

    fn frame_mark(&self) {}

    fn message(&self, _: &str) {}
}

static PLOTS: Plots = Plots(Mutex::new(Vec::new()));

const BEHIND: &str = "frame size behind the window (pixels, shown as ms)";
const AGE: &str = "event to present (microseconds)";

fn times(name: &str) -> usize {
    PLOTS
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(plotted, _)| *plotted == name)
        .count()
}

/// How many pixels wider than its first the window gets, one pixel at a frame, before it is as it was. Frames are
/// built a thousand times a second on a fast machine: a window a pixel wider for each would pass 8192 pixels, which
/// is as wide as a render target gets, and nothing would be shown.
const SPAN: u32 = 200;

/// Runs an app for 400 ms whose window is a pixel wider at every frame when `resizing`, and otherwise keeps its
/// size and says it animates, so that frames are built all the same.
fn run(resizing: bool) {
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let seen = Rc::new(Seen::default());
    let started: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    let marker = started.clone();
    let mut frames = 0_u32;

    h.app.window(
        WindowDesc::new("behind").size(60, 40),
        Counting::new(seen.clone(), move |_, _| {
            let window = control.created.borrow()[0].0;
            let first = marker.get().unwrap_or_else(Instant::now);

            marker.set(Some(first));

            if first.elapsed() > Duration::from_millis(400) {
                handle.quit();
            } else if resizing {
                frames += 1;

                control.resize(window, (60 + frames % SPAN, 40));
            }

            // Not resizing, it animates, which is a reason for a frame at every turn.
            !resizing
        }),
    );

    h.run().expect("the run ends well");

    assert!(seen.frames.borrow().len() > 5, "frames were built");
}

#[test]
fn images_shown_behind_their_window_are_counted_and_images_of_its_size_are_not() {
    if !have_gpu() {
        return;
    }

    set_profiler(&PLOTS);

    let _one = one_at_a_time();

    // The size changes while each frame is built and drawn: the image shown is behind the window.
    run(true);

    let behind = times(BEHIND);

    assert!(behind > 0, "no image was shown behind its window");

    // Its age is noted though no overlay is on: the profiler is enough.
    assert!(times(AGE) > 0, "the age of a frame was not noted");

    let sum: i64 = PLOTS
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(plotted, _)| *plotted == BEHIND)
        .map(|(_, pixels)| pixels)
        .sum();

    assert!(
        sum >= 1000 * behind as i64,
        "at least a pixel each, said in thousandths"
    );

    // A window that keeps its size shows images of its size.
    PLOTS.0.lock().unwrap().clear();

    run(false);

    assert_eq!(
        times(BEHIND),
        0,
        "an image of the window's size was behind it"
    );
}
