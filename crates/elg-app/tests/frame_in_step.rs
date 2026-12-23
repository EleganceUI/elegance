//! A window that the window system changes and waits on (a size that the person drags it to) has the frame of its new
//! size built inside the system's handling of the change, whatever would hold the frame back in a turn, so that the
//! change and the frame are shown together.

mod common;

use common::*;
use elg_app::WindowDesc;
use elg_platform::{Host, HostStep, WindowId};
use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Turns the host until `done` says so, or for at most `limit`.
fn turn_until(host: &mut dyn Host, limit: Duration, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;

    while !done() && Instant::now() < deadline {
        if let HostStep::Finished = host.turn() {
            return;
        }

        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_change_that_the_window_system_waits_on_has_its_frame_built_at_once_and_a_turn_alone_does_not()
{
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let sizes: Rc<RefCell<Vec<(u32, u32)>>> = Rc::default();
    let built = sizes.clone();
    let seen = Rc::new(Seen::default());
    let shown = h.shown.clone();

    // The window has a clock, and no tick ever comes: after its first frame a turn holds it until the time for the
    // tick is up, which is far.
    h.control.initial_frame_clock.set(true);
    h.app.set_gate_timeout(Duration::from_secs(600));
    h.control.hosted.set(true);

    h.app.window(
        WindowDesc::new("in step").size(60, 40),
        Counting::new(seen, move |_, request| {
            built.borrow_mut().push(request.pixel_size);

            false
        }),
    );

    let outcome = h.run_on_loop(move |host| {
        host.start()?;

        let long = Duration::from_secs(10);

        turn_until(host, long, || !sizes.borrow().is_empty());

        let window = control.created.borrow()[0].0;
        let log = control.log(window);

        // The first frame is built before the window is shown, and waits for no tick; one of the window shown does.
        turn_until(host, long, || log.shown.get());
        control.resize(window, (65, 40));
        turn_until(host, long, || sizes.borrow().last() == Some(&(65, 40)));

        assert!(log.frames_expected.get() > 0, "a tick is waited for");

        // Changed, outside a change that the system waits on: the turns hold the frame for the tick.
        let before = sizes.borrow().len();

        control.resize(window, (70, 40));
        turn_until(host, Duration::from_secs(1), || false);

        assert_eq!(sizes.borrow().len(), before, "held for the tick");

        // Changed by the system, which waits: the frame of the new size is built in its handling of the change, and
        // shown before the handling ends. A window system that takes images from any thread has it shown by the
        // render thread, and none is held: an image of a swapchain that is held and never presented is one that the
        // swapchain does not get back.
        log.in_step.set(true);
        control.resize(window, (80, 40));

        let images = images_in(&shown, window.0);

        host.frame_in_step(WindowId(window.0));

        assert_eq!(sizes.borrow().last(), Some(&(80, 40)), "built at once");
        assert_eq!(images_in(&shown, window.0), images + 1, "shown in step");
        assert_eq!(held_in(&shown, window.0), 0, "none held");

        // Where the system takes the images with the change only from the thread of the window, the image is held for
        // it.
        log.hands_over.set(true);
        control.resize(window, (90, 40));
        host.frame_in_step(WindowId(window.0));

        assert_eq!(sizes.borrow().last(), Some(&(90, 40)), "built at once");
        assert_eq!(held_in(&shown, window.0), 1, "held for the window");

        host.finish()?;

        Ok(ExitCode::SUCCESS)
    });

    outcome.expect("the run ends well");
}

#[test]
fn while_frames_are_in_step_a_turn_builds_one_of_its_own_only_after_two_refreshes_with_none() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let sizes: Rc<RefCell<Vec<(u32, u32)>>> = Rc::default();
    let built = sizes.clone();
    let seen = Rc::new(Seen::default());

    // No clock: the app paces the window, by its screen, which refreshes once a second.
    h.control.initial_refresh_millihertz.set(Some(1000));
    h.control.hosted.set(true);

    h.app.window(
        WindowDesc::new("in step").size(60, 40),
        Counting::new(seen, move |_, request| {
            built.borrow_mut().push(request.pixel_size);

            false
        }),
    );

    let outcome = h.run_on_loop(move |host| {
        host.start()?;

        let long = Duration::from_secs(10);

        turn_until(host, long, || !sizes.borrow().is_empty());

        let window = control.created.borrow()[0].0;
        let log = control.log(window);

        turn_until(host, long, || log.shown.get());

        // A frame in step with a change, then a change that the window system does not wait on.
        log.in_step.set(true);
        control.resize(window, (70, 40));
        host.frame_in_step(WindowId(window.0));
        control.resize(window, (75, 40));

        let started = Instant::now();

        // Past the spacing of frames that the app keeps (0.9 of a refresh), not yet two refreshes.
        turn_until(host, Duration::from_millis(1400), || false);

        assert_eq!(sizes.borrow().last(), Some(&(70, 40)), "no frame of a turn");

        turn_until(host, long, || sizes.borrow().last() == Some(&(75, 40)));

        assert_eq!(sizes.borrow().last(), Some(&(75, 40)), "built in the end");
        assert!(
            started.elapsed() >= Duration::from_millis(1900),
            "after two refreshes"
        );

        host.finish()?;

        Ok(ExitCode::SUCCESS)
    });

    outcome.expect("the run ends well");
}

#[test]
fn a_window_that_hands_all_frames_over_coalesces_resizes_steps_size_changes_and_reopens_stalled_gates()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let seen = Rc::new(Seen::default());
    let shown = h.shown.clone();

    // Match Wayland: compositor frame callbacks pace frames and every frame is handed over.
    h.control.initial_frame_clock.set(true);
    h.control.initial_hands_all_over.set(true);
    h.app.set_gate_timeout(Duration::from_secs(600));
    h.control.hosted.set(true);

    h.app.window(
        WindowDesc::new("wayland hand-over").size(60, 40),
        Counting::new(seen, |_, _| false),
    );

    let outcome = h.run_on_loop(move |host| {
        host.start()?;

        let long = Duration::from_secs(10);
        let window = control.created.borrow()[0].0;
        let log = control.log(window);
        let presented_size = || {
            shown
                .lock()
                .unwrap()
                .get(&elg_render::WindowId(window.0))
                .unwrap()
                .lock()
                .unwrap()
                .size
        };

        assert!(log.shown.get(), "shown with first frame");
        assert_eq!(held_in(&shown, window.0), 1, "first frame was held");
        assert_eq!(
            images_in(&shown, window.0),
            1,
            "first frame presented by UI thread on show"
        );
        assert_eq!(presented_size(), (60, 40));

        // 1. A size change after a tick steps synchronously before returning from `turn()`,
        //    closing the gate so subsequent resizes coalesce instead of queueing FIFO frames.
        control.send(elg_platform::Event::FrameDue(window));
        control.resize(window, (80, 50));
        host.turn();

        assert_eq!(held_in(&shown, window.0), 2, "resize frame held");
        assert_eq!(
            images_in(&shown, window.0),
            2,
            "resize frame presented in step before turn returns"
        );
        assert_eq!(presented_size(), (80, 50));

        // Rapid resizes arriving before the next tick build zero intermediate frames.
        for size in [(82, 51), (84, 52), (86, 53), (88, 54), (90, 55)] {
            control.resize(window, size);
        }
        host.turn();

        assert_eq!(
            held_in(&shown, window.0),
            2,
            "intermediate resizes coalesced while gate is closed"
        );
        assert_eq!(images_in(&shown, window.0), 2);

        // Once the compositor tick arrives, a single turn presents only the latest size.
        control.send(elg_platform::Event::FrameDue(window));
        host.turn();

        assert_eq!(held_in(&shown, window.0), 3);
        assert_eq!(images_in(&shown, window.0), 3);
        assert_eq!(presented_size(), (90, 55));

        // 2. An async steady-state frame at (90, 55) closes the gate; if a resize arrives before
        //    `present_held()` runs, the stale image is skipped, the gate reopens immediately
        //    (no 100ms timeout stall), and (120, 70) is built and presented in that same turn.
        control.send(elg_platform::Event::FrameDue(window));
        control.send(elg_platform::Event::Exposed(window));
        host.turn();

        let deadline = Instant::now() + long;
        while held_in(&shown, window.0) < 4 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }

        assert_eq!(held_in(&shown, window.0), 4, "steady-state frame held");
        assert_eq!(
            images_in(&shown, window.0),
            3,
            "steady-state frame not presented directly by render thread"
        );

        // No FrameDue sent here: reopening must happen because the gated frame was skipped.
        control.resize(window, (120, 70));
        host.turn();

        assert_eq!(
            held_in(&shown, window.0),
            5,
            "resized frame built immediately after reopening gate"
        );
        assert_eq!(
            images_in(&shown, window.0),
            4,
            "stale (90, 55) held image skipped and (120, 70) presented in step"
        );
        assert_eq!(presented_size(), (120, 70));

        host.finish()?;

        Ok(ExitCode::SUCCESS)
    });

    outcome.expect("the run ends well");
}
