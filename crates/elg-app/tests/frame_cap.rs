//! A window that is only changed or animating is built a frame no oftener than its screen refreshes, whatever the
//! rate of what changes it.
//!
//! The tests do not count the frames that fit in a time: that is how fast the machine draws, and the first frames
//! of a software adapter or of Metal are slow, as the pipelines are made when they are first drawn with and the
//! window waits for them. What the cap says is how close two builds may be, so the tests measure that (the gap in
//! the middle of those measured), from the time that two images have been shown, and give the run a long deadline in
//! which to build enough frames.

mod common;

use common::*;
use elg_app::WindowDesc;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long the run may take: a window that does not build enough frames fails and does not hang.
const DEADLINE: Duration = Duration::from_secs(60);

/// What a run of a window that is built again and again saw.
struct Measured {
    /// When each frame after the first two images was built.
    times: Vec<Instant>,
    /// How many times the screen was asked how often it refreshes.
    asked: u32,
    /// How long the run took, from the start to the end.
    run: Duration,
}

impl Measured {
    /// The time between two builds that is in the middle of those measured. Not the shortest: a build that is
    /// stamped by the run and called by the content some time later (a thread that lost its core in between)
    /// makes one gap short, and the cap is what the others say.
    fn typical_gap(&self) -> Duration {
        let mut gaps: Vec<Duration> = self
            .times
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .collect();

        gaps.sort();

        gaps[gaps.len() / 2]
    }
}

/// Runs a window that is built until `frames` frames were built after the first two images were shown. With
/// `changing` the window is given another size at every build, as a pointer that reports a thousand times a second
/// makes another change before each frame; with `animating` it says that it animates at every frame, as a
/// transition that does not end does. `refresh_millihertz` is the fake screen's, or the default of a very fast one.
fn measure(
    frames: usize,
    refresh_millihertz: Option<u32>,
    changing: bool,
    animating: bool,
) -> Measured {
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let shown = h.shown.clone();
    let seen = Rc::new(Seen::default());
    let times: Rc<RefCell<Vec<Instant>>> = Rc::default();
    let recorded = times.clone();
    let started: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
    let marker = started.clone();
    let mut width = 60;

    h.control.initial_refresh_millihertz.set(refresh_millihertz);

    h.app.window(
        WindowDesc::new("capped").size(60, 40),
        Counting::new(seen, move |_, _| {
            let window = control.created.borrow()[0].0;
            let first = marker.get().unwrap_or_else(Instant::now);

            marker.set(Some(first));

            if images_in(&shown, window.0) >= 2 {
                recorded.borrow_mut().push(Instant::now());
            }

            if recorded.borrow().len() >= frames || first.elapsed() > DEADLINE {
                handle.quit();
            } else if changing {
                width += 1;

                control.resize(window, (width, 40));
            }

            animating
        }),
    );

    let began = Instant::now();

    h.run().expect("the run ends well");

    let window = h.control.created.borrow()[0].0;
    let times = times.borrow().clone();

    Measured {
        times,
        asked: h.control.log(window).refresh_asked.get(),
        run: began.elapsed(),
    }
}

/// Half a refresh of a screen of 60 Hz: a window that is capped is built a refresh, a little less, after its last
/// frame, and one that is not is built at every turn, which is a few thousand times a second.
const HALF_A_REFRESH: Duration = Duration::from_millis(8);

#[test]
fn a_window_that_is_changed_at_every_turn_is_built_about_once_for_each_refresh() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let measured = measure(12, Some(60_000), true, false);

    // At least: a window that animates may be built once more before the end that the last frame asked for.
    assert!(measured.times.len() >= 12, "frames in {DEADLINE:?}");
    assert!(
        measured.typical_gap() >= HALF_A_REFRESH,
        "frames were built {:?} apart on a screen of 60 Hz",
        measured.typical_gap()
    );
}

#[test]
fn a_window_that_animates_with_nothing_to_draw_is_built_about_once_for_each_refresh() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let measured = measure(12, Some(60_000), false, true);

    // At least: a window that animates may be built once more before the end that the last frame asked for.
    assert!(measured.times.len() >= 12, "frames in {DEADLINE:?}");
    assert!(
        measured.typical_gap() >= HALF_A_REFRESH,
        "frames were built {:?} apart on a screen of 60 Hz",
        measured.typical_gap()
    );
}

#[test]
fn the_screen_is_asked_how_often_it_refreshes_once_a_second_however_many_frames_are_built() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    // The fake screen is a very fast one: a frame is built at every turn.
    let measured = measure(40, None, true, false);
    let built = measured.times.len();
    let asked = measured.asked;

    assert!(built >= 40, "frames in {DEADLINE:?}");

    // Once a second, and once at the start: a machine that takes a few seconds to draw its first frames is asked a
    // few times, and one that asked at every frame would be asked as often as it built.
    assert!(asked >= 1, "never asked");
    assert!(
        u64::from(asked) <= 1 + measured.run.as_secs(),
        "asked {asked} times for {built} frames in {:?}",
        measured.run
    );
}
