//! The UI thread builds the next frame while the render thread draws the last: a window that animates is
//! not built one frame, then drawn, then built again.

mod common;

use common::*;
use elg_app::WindowDesc;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long building a frame and showing an image each take.
const STAGE: Duration = Duration::from_millis(10);

/// How many frames the window is built before the run ends.
const FRAMES: u64 = 40;

#[test]
fn a_window_that_animates_is_built_while_the_frame_before_is_drawn() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let shown = h.shown.clone();
    let seen = Rc::new(Seen::default());
    let started: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    let marker = started.clone();
    // For each frame built, whether the frame before it was still being drawn.
    let overlapped = Rc::new(Cell::new(0_usize));
    let counted = overlapped.clone();
    let mut built = 0_u64;

    h.app.window(
        WindowDesc::new("pipelined").size(60, 40),
        Counting::new(seen.clone(), move |_, _| {
            built += 1;

            // The screen takes 10 ms to show an image, which is known once the window is there.
            if let Some(record) = shown.lock().unwrap().get(&elg_render::WindowId(1)) {
                let mut record = record.lock().unwrap();

                record.show_delay = STAGE;

                // This is frame `built`: the frames before it were posted, and if the last of them has
                // not been shown, the thread that draws is at it as this one is built.
                if built > 3 && record.count + 1 < built {
                    counted.set(counted.get() + 1);
                }
            }

            let first = marker.get().unwrap_or_else(Instant::now);

            marker.set(Some(first));

            // A number of frames and not a time: the first frames of a software adapter or of Metal are slow,
            // and a run of 800 ms from the first of them has built a handful. The deadline is for a window that
            // stopped building, which fails and does not hang.
            if built >= FRAMES || first.elapsed() > Duration::from_secs(60) {
                handle.quit();
            }

            // Building takes 10 ms as well, and the window animates at every frame.
            std::thread::sleep(STAGE);

            true
        }),
    );

    h.run().expect("the run ends well");

    let total = seen.frames.borrow().len();

    // One after the other, a frame is drawn before the next is built: none overlap. With the draw of
    // one frame under way as the next is built, most do.
    assert!(
        overlapped.get() >= 5,
        "{} of {total} frames were built while the frame before was drawn",
        overlapped.get()
    );
}
