//! A window that the window system's clock paces is built once for each tick of it: one frame is posted, the next
//! is not built until the display says it is ready (`Event::FrameDue`) or the time for the tick is up. A frame that
//! the render thread says was not presented has no tick to come: the next is built a refresh after that answer.
//! Nothing sleeps for the window, and the fake system here sends the ticks when a test says.
//!
//! The tests do not race a clock: each gives the window the time for its tick that makes the way the gate was
//! opened the only way it can have been (a very long one, to show that a tick or an answer opened it; a short one, to
//! show that the time did), waits for frames by their number and not by the time they take, and gives the run a long
//! deadline, as the first frames of a software adapter are slow.

mod common;

use common::*;
use elg_app::{FrameClock, WindowDesc};
use elg_core::profile::{self, Profiler};
use elg_platform::Event;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a run may take: a window that stopped building fails and does not hang.
const DEADLINE: Duration = Duration::from_secs(60);

/// Counts how often each zone ran: what `ELG_PROFILE=1` says each second, which is how a run on a compositor tells
/// what let each frame through.
struct Counts;

static COUNTS: Mutex<Vec<(&'static str, usize)>> = Mutex::new(Vec::new());

impl Profiler for Counts {
    fn zone_begin(&self, name: &'static str) {
        let mut counts = COUNTS.lock().unwrap_or_else(PoisonError::into_inner);

        match counts.iter_mut().find(|(known, _)| *known == name) {
            Some((_, runs)) => *runs += 1,
            None => counts.push((name, 1)),
        }
    }

    fn zone_end(&self) {}

    fn plot(&self, _name: &'static str, _value: i64) {}

    fn frame_mark(&self) {}

    fn message(&self, _text: &str) {}
}

static COUNTER: Counts = Counts;

/// Starts counting the zones from nothing. Called with the lock of the loops held, so that one run counts alone.
fn count_zones() {
    profile::set_profiler(&COUNTER);
    COUNTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

/// How many times the zone `name` ran since `count_zones`.
fn runs_of(name: &str) -> usize {
    let counts = COUNTS.lock().unwrap_or_else(PoisonError::into_inner);

    counts
        .iter()
        .find(|(known, _)| *known == name)
        .map_or(0, |(_, runs)| *runs)
}

/// The zones that tell what became of the gate of the window: how many frames were built and posted, what let each
/// through (a tick, its time, the answer that the one before was not presented), and the ticks that found none waiting.
const GATE_ZONES: [&str; 6] = [
    "build frame",
    "post the frame",
    "count: gate opened by the tick",
    "count: gate opened by its time",
    "count: gate spaced after a frame that was not presented",
    "count: tick that no frame was waiting for",
];

/// What each of `GATE_ZONES` counted, in one line.
fn gate_counts() -> String {
    GATE_ZONES
        .iter()
        .map(|name| format!("{name}: {}", runs_of(name)))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Waits for the next frame to be built. When none comes in time it fails with the counts of the gate, so that a run on
/// a machine that cannot be looked at says which frame stopped and what had let the ones before it through.
fn hear(heard: &mpsc::Receiver<Instant>, what: &str) -> Instant {
    heard
        .recv_timeout(DEADLINE)
        .unwrap_or_else(|error| panic!("{what}: {error:?}; {}", gate_counts()))
}

/// A time for the tick that no test waits for.
const NEVER: Duration = Duration::from_secs(600);

/// Runs a window that the clock paces, changed at every build (it is given another size) or, with `animating`, that
/// says it animates at every build, with `drive` running on a thread of its own: it is told when each frame is built,
/// and sends ticks and ends the run when it likes. `gate_timeout` is how long the window waits for a tick, and
/// `refresh_millihertz` how often the fake screen refreshes (a very fast one where none). Says when
/// each frame was built, how many ticks were asked for, and how many had been asked for when each frame was built
/// (the frames posted before it).
fn run_with_clock(
    animating: bool,
    gate_timeout: Duration,
    refresh_millihertz: Option<u32>,
    drive: impl FnOnce(mpsc::Receiver<Instant>, Box<dyn Fn(Event) + Send>, elg_app::AppHandle)
    + Send
    + 'static,
) -> (Vec<Instant>, u32, Vec<u32>) {
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let send = h.control.sender();
    let (told, heard) = mpsc::channel();
    let seen = Rc::new(Seen::default());
    let times: Rc<RefCell<Vec<Instant>>> = Rc::default();
    let recorded = times.clone();
    let asked: Rc<RefCell<Vec<u32>>> = Rc::default();
    let asked_at = asked.clone();
    let mut width = 60;
    let began = Instant::now();

    h.app.set_frame_clock(FrameClock::Display);
    h.app.set_gate_timeout(gate_timeout);
    h.control.initial_frame_clock.set(true);
    h.control.initial_refresh_millihertz.set(refresh_millihertz);

    h.app.window(
        WindowDesc::new("clocked").size(60, 40),
        Counting::new(seen, move |_, _| {
            let window = control.created.borrow()[0].0;
            let now = Instant::now();

            recorded.borrow_mut().push(now);
            asked_at
                .borrow_mut()
                .push(control.log(window).frames_expected.get());
            let _ = told.send(now);

            if began.elapsed() > DEADLINE {
                handle.quit();
            }

            if !animating {
                width += 1;

                control.resize(window, (width, 40));
            }

            animating
        }),
    );

    // The run ends when the driver does, whatever it ends with: a check that fails there must not leave a window
    // that waits for a tick that nothing sends.
    let quit = h.app.handle();
    let ender = h.app.handle();
    let driver = std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drive(heard, Box::new(send), quit)
        }));

        ender.quit();

        outcome
    });

    h.run().expect("the run ends well");

    if let Err(panic) = driver.join().expect("the driver thread") {
        std::panic::resume_unwind(panic);
    }

    let window = h.control.created.borrow()[0].0;
    let expected = h.control.log(window).frames_expected.get();
    let times = times.borrow().clone();
    let asked = asked.borrow().clone();

    (times, expected, asked)
}

#[test]
fn a_window_with_a_clock_is_not_built_again_until_its_tick_comes() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    count_zones();

    let (built, expected, _) = run_with_clock(false, NEVER, None, |heard, send, quit| {
        let window = elg_platform::WindowId(1);
        let mut early = 0;

        // The first frame is built before the window is shown, for which no tick is asked or waited for: the second
        // is built without one (a window whose first frame waited for a tick that it never asked for would be
        // held for the time of the tick, and the popup that was shown after its first frame would come late).
        heard.recv_timeout(DEADLINE).expect("the first frame");
        heard
            .recv_timeout(DEADLINE)
            .expect("the second frame, with no tick");

        // The window changes at every build and its time is out of reach, so a frame that is built can only have
        // been let through by a tick: after each, the window is left alone, and the next is built when the tick is sent.
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(300));

            while heard.try_recv().is_ok() {
                early += 1;
            }

            send(Event::FrameDue(window));
            heard
                .recv_timeout(DEADLINE)
                .expect("a frame after the tick");
        }

        quit.quit();

        assert_eq!(early, 0, "{early} frames were built before the tick");
    });

    // One tick was asked for before each frame that was posted to a shown window, and none was posted that was not
    // asked for: the first frame was built before the window was shown, which is for no tick (see the test below).
    assert_eq!(built.len(), 7);
    assert_eq!(expected, 6);

    // What the profiler says: each of the five frames after the second was let through by a tick.
    assert_eq!(runs_of("count: gate opened by the tick"), 5);
    assert_eq!(runs_of("count: gate opened by its time"), 0);
    assert_eq!(
        runs_of("count: gate spaced after a frame that was not presented"),
        0
    );
}

#[test]
fn a_tick_that_never_comes_is_waited_for_until_the_time_is_up_and_no_longer() {
    if !have_gpu() {
        return;
    }

    const TIME: Duration = Duration::from_millis(200);

    let _one = one_at_a_time();

    count_zones();

    let (built, _, _) = run_with_clock(false, TIME, None, |heard, _send, quit| {
        // No tick is sent: six frames are built, which only the time can have let through.
        for _ in 0..6 {
            heard.recv_timeout(DEADLINE).expect("a frame");
        }

        quit.quit();
    });

    assert!(built.len() >= 6, "{} frames", built.len());

    let mut gaps: Vec<Duration> = built.windows(2).map(|pair| pair[1] - pair[0]).collect();

    gaps.sort();

    // A frame is built at least the time after the one before (a little less: the gate is closed when a frame is
    // posted, a few moments after it was built). Waiting for the tick for ever would build no frame, which the
    // wait above does not allow, and not waiting would build them at every turn.
    let typical = gaps[gaps.len() / 2];

    assert!(
        typical >= TIME * 3 / 4,
        "the frames were built {typical:?} apart, and the time for a tick is {TIME:?}"
    );

    // What the profiler says: the frames after the second were let through by the time (the first frame, of a
    // window that was not shown, waits for no tick), and no tick came.
    assert!(runs_of("count: gate opened by its time") >= 4);
    assert_eq!(runs_of("count: gate opened by the tick"), 0);
}

#[test]
fn a_frame_that_was_not_presented_has_no_tick_to_wait_for() {
    if !have_gpu() {
        return;
    }

    /// How many frames are built while the window is hidden, and with no tick.
    const FRAMES: usize = 20;

    let _one = one_at_a_time();

    count_zones();

    let (built, _, _) = run_with_clock(true, NEVER, None, |heard, send, quit| {
        let window = elg_platform::WindowId(1);

        // The first frame is built before the window is shown and the second after, and the second waits for its tick.
        // Both are heard before the window is hidden, so that the tick that is sent ends that wait whatever the
        // threads do.
        hear(&heard, "the first frame");
        hear(&heard, "the second frame");

        // The window is hidden, and the tick that is sent ends the wait for the second frame. The frame that it lets
        // through is answered as not presented: there is no tick to come for it, and the next is built a refresh
        // after the answer (at once on the fake screen, which is a very fast one), and so on, with no tick and no
        // time that ends (it is out of reach).
        send(Event::VisibilityChanged {
            window,
            visible: false,
        });
        send(Event::FrameDue(window));

        for number in 1..=FRAMES {
            hear(
                &heard,
                &format!("frame {number} of {FRAMES} of the hidden window"),
            );
        }

        quit.quit();
    });

    assert!(built.len() > FRAMES, "{} frames", built.len());

    // What the profiler says: each frame after the tick was let through by the answer that its own was not shown.
    assert!(runs_of("count: gate spaced after a frame that was not presented") >= FRAMES - 1);
    assert_eq!(runs_of("count: gate opened by its time"), 0);
}

#[test]
fn a_window_that_keeps_asking_for_frames_that_show_nothing_is_built_a_refresh_apart() {
    if !have_gpu() {
        return;
    }

    /// How many frames are built after the window was hidden.
    const FRAMES: usize = 8;

    let _one = one_at_a_time();

    // A screen of 20 Hz: 45 ms from the answer that a frame showed nothing to the next build.
    let (built, _, _) = run_with_clock(true, NEVER, Some(20_000), |heard, send, quit| {
        let window = elg_platform::WindowId(1);

        // The second frame waits for its tick, which is sent with the hiding, once both frames are built.
        hear(&heard, "the first frame");
        hear(&heard, "the second frame");

        // Hidden, every frame of the window shows nothing, and the window animates, so it wants a frame at once.
        send(Event::VisibilityChanged {
            window,
            visible: false,
        });
        send(Event::FrameDue(window));

        for number in 1..=FRAMES {
            hear(
                &heard,
                &format!("frame {number} of {FRAMES} of the hidden window"),
            );
        }

        quit.quit();
    });

    // The frames after the first two, which were built before the window was hidden. Without the spacing they are
    // built as fast as the two threads answer each other, a few thousand times a second; with it, a refresh (45 ms)
    // apart, and a machine that is slow makes the gaps longer and not shorter.
    let mut gaps: Vec<Duration> = built[2..]
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .collect();

    gaps.sort();

    let typical = gaps[gaps.len() / 2];

    assert!(
        typical >= Duration::from_millis(30),
        "the frames of a hidden window were built {typical:?} apart on a screen of 20 Hz"
    );
}

#[test]
fn no_tick_is_asked_for_the_frame_of_a_window_that_is_not_shown_yet() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    // The first frame of a window is built and drawn before the window is shown, as that of a popup is. A tick that is
    // asked for it is one that the window system never gives: the frame is not committed, and the callback that was
    // asked for holds back the redraw that showing the window brings, so that the window stays empty. The second
    // frame, of the window that is shown by then, is built with no tick to wait for (the time for one is out of reach).
    let (built, _, asked) = run_with_clock(false, NEVER, None, |heard, _send, quit| {
        heard.recv_timeout(DEADLINE).expect("the first frame");
        heard
            .recv_timeout(DEADLINE)
            .expect("the second frame, which waits for no tick");

        quit.quit();
    });

    // When the second frame was built the first had been posted, and no tick had been asked for it. (Read at the build,
    // not at the end of the run: a frame may be posted after the second before the run ends.)
    assert!(built.len() >= 2);
    assert_eq!(
        asked[1], 0,
        "a tick was asked for the frame of a window that was not shown"
    );
}
