//! A window's fullscreen state and the requests for it, on a platform that is only data: the
//! platform is told what the app asks, and the test says what the platform reports.

mod common;

use common::*;
use elg_app::{WindowDesc, WindowHandle};
use elg_platform::{Event, WindowId};
use elg_reactive::Scope;
use std::cell::RefCell;
use std::rc::Rc;

type Step = Box<dyn FnMut(&WindowHandle, &Control)>;

/// One step to each frame of the window, the next frame asked for until the steps are used, and
/// then the app quits. What a step asks reaches the platform before the next step runs, and what the
/// platform is told to report is reported before it too.
fn run_steps(desc: WindowDesc, steps: Vec<Step>) -> Rc<WindowLog> {
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let mut steps = steps.into_iter();

    h.app.window(
        desc,
        Counting::new(Rc::default(), move |_, request| {
            match steps.next() {
                Some(mut step) => {
                    step(&request.window, &control);
                    request.window.request_frame();
                }
                None => handle.quit(),
            }

            false
        }),
    );

    h.run().expect("the run ends well");

    h.control.log(WindowId(1))
}

fn desc() -> WindowDesc {
    WindowDesc::new("fullscreen").size(60, 40)
}

fn report(control: &Control, fullscreen: bool) {
    control.send(Event::FullscreenChanged {
        window: WindowId(1),
        fullscreen,
    });
}

#[test]
fn a_window_asked_for_fullscreen_when_made_is_not_fullscreen_until_the_platform_says_so() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let seen = reads.clone();

    let log = run_steps(
        desc().fullscreen(true),
        vec![
            Box::new({
                let seen = seen.clone();

                move |window, control| {
                    seen.borrow_mut().push(window.is_fullscreen());
                    report(control, true);
                }
            }),
            Box::new(move |window, _| seen.borrow_mut().push(window.is_fullscreen())),
        ],
    );

    // It was asked for when the window was made, and not again.
    assert!(log.made_fullscreen.get());
    assert!(log.fullscreen_requests.borrow().is_empty());
    assert_eq!(*reads.borrow(), vec![false, true]);
}

#[test]
fn requests_are_passed_on_whatever_the_read_says_and_a_refusal_changes_nothing() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let seen = reads.clone();

    let log = run_steps(
        desc(),
        vec![
            // To leave what is not fullscreen, and to enter twice, which the platform refuses.
            Box::new(|window, _| window.leave_fullscreen()),
            Box::new(|window, _| window.enter_fullscreen()),
            Box::new(move |window, _| {
                seen.borrow_mut().push(window.is_fullscreen());
                window.enter_fullscreen();
            }),
            Box::new(|_, _| {}),
        ],
    );

    assert_eq!(*log.fullscreen_requests.borrow(), vec![false, true, true]);
    assert_eq!(*reads.borrow(), vec![false]);
}

#[test]
fn the_read_follows_what_the_platform_reports_whoever_changed_it() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let (first, second, third) = (reads.clone(), reads.clone(), reads.clone());

    run_steps(
        desc(),
        vec![
            // The user or the system enters it, with no request from the app.
            Box::new(|_, control| report(control, true)),
            Box::new(move |window, control| {
                first.borrow_mut().push(window.is_fullscreen());
                report(control, false);
            }),
            Box::new(move |window, _| second.borrow_mut().push(window.is_fullscreen())),
            Box::new(move |window, _| third.borrow_mut().push(window.is_fullscreen())),
        ],
    );

    assert_eq!(*reads.borrow(), vec![true, false, false]);
}

#[test]
fn an_effect_that_read_the_state_runs_again_when_it_changes_and_when_the_window_goes() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let runs = Rc::new(RefCell::new(Vec::new()));
    let record = runs.clone();
    let scope = Rc::new(Scope::new());
    let owner = scope.clone();

    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let closing: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
    let keep = closing.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            match number {
                1 => {
                    let window = request.window.clone();
                    let record = record.clone();

                    owner.run(|| {
                        elg_reactive::effect(move || {
                            record.borrow_mut().push(window.is_fullscreen())
                        })
                    });

                    report(&control, true);
                    request.window.request_frame();
                }
                2 => {
                    report(&control, false);
                    request.window.request_frame();
                }
                3 => {
                    // The window ends, which is a change of the state too, if it was fullscreen.
                    report(&control, true);
                    request.window.request_frame();
                }
                4 => {
                    *keep.borrow_mut() = Some(request.window.clone());
                    request.window.close();
                }
                _ => handle.quit(),
            }

            false
        }),
    );

    h.run().expect("the run ends well");

    // Once as it was made, then each change, and last the window going.
    assert_eq!(*runs.borrow(), vec![false, true, false, true, false]);

    // A handle that outlived the window reads false, and asks nothing of it.
    let kept = closing.borrow().clone().expect("kept");

    assert!(!kept.is_fullscreen());

    kept.enter_fullscreen();
    kept.toggle_fullscreen();

    assert!(
        h.control
            .log(WindowId(1))
            .fullscreen_requests
            .borrow()
            .is_empty()
    );
}

#[test]
fn a_request_to_enter_followed_at_once_by_one_to_leave_gives_the_platform_both() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    let log = run_steps(
        desc(),
        vec![
            Box::new(|window, _| {
                window.enter_fullscreen();
                window.leave_fullscreen();
            }),
            Box::new(|_, _| {}),
        ],
    );

    assert_eq!(*log.fullscreen_requests.borrow(), vec![true, false]);
}

#[test]
fn toggling_twice_asks_for_the_opposite_of_the_request_that_waits_and_not_of_the_read() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    let log = run_steps(
        desc(),
        vec![
            Box::new(|window, _| {
                // The read is false and nothing is pending: enter. Then the opposite of that.
                window.toggle_fullscreen();
                window.toggle_fullscreen();
            }),
            Box::new(|window, control| {
                // A report that is no change leaves the request pending.
                window.enter_fullscreen();
                report(control, false);
            }),
            Box::new(|window, control| {
                window.toggle_fullscreen();
                report(control, true);
            }),
            Box::new(|window, _| {
                // The report was a change, which ended what was pending: the opposite of the read.
                window.toggle_fullscreen();
            }),
            Box::new(|_, _| {}),
        ],
    );

    assert_eq!(
        *log.fullscreen_requests.borrow(),
        vec![true, false, true, false, false]
    );
}

#[test]
fn a_handle_to_no_window_is_not_fullscreen_and_asks_nothing() {
    let none = WindowHandle::none();

    assert!(!none.is_fullscreen());

    none.enter_fullscreen();
    none.leave_fullscreen();
    none.toggle_fullscreen();

    assert!(!none.is_fullscreen());
}

#[test]
fn a_window_that_is_still_open_when_the_run_ends_is_gone_and_not_fullscreen() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let runs = Rc::new(RefCell::new(Vec::new()));
    let record = runs.clone();
    let scope = Rc::new(Scope::new());
    let kept: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
    let keep = kept.clone();

    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            match number {
                1 => {
                    let window = request.window.clone();
                    let record = record.clone();

                    scope.run(|| {
                        elg_reactive::effect(move || {
                            record.borrow_mut().push(window.is_fullscreen());
                        });
                    });

                    *keep.borrow_mut() = Some(request.window.clone());
                    report(&control, true);
                    request.window.request_frame();
                }
                // The app quits with the window open and fullscreen.
                _ => handle.quit(),
            }

            false
        }),
    );

    h.run().expect("the run ends well");

    let kept = kept.borrow().clone().expect("kept");

    assert!(!kept.is_fullscreen());
    assert_eq!(*runs.borrow(), vec![false, true, false]);

    kept.enter_fullscreen();

    assert!(
        h.control
            .log(WindowId(1))
            .fullscreen_requests
            .borrow()
            .is_empty()
    );
}

#[test]
fn a_request_made_in_the_turn_the_app_quits_in_still_reaches_the_platform() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, request| {
            request.window.enter_fullscreen();
            handle.quit();

            false
        }),
    );

    h.run().expect("the run ends well");

    assert_eq!(
        *h.control.log(WindowId(1)).fullscreen_requests.borrow(),
        vec![true]
    );
}

#[test]
fn a_report_for_a_window_that_has_closed_changes_nothing() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let kept: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
    let keep = kept.clone();

    // The first window closes, and the second, which keeps the app going, tells of the first
    // afterwards.
    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, request| {
            *keep.borrow_mut() = Some(request.window.clone());
            request.window.close();

            false
        }),
    );

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            match number {
                1..=3 => request.window.request_frame(),
                4 => {
                    control.send(Event::FullscreenChanged {
                        window: WindowId(1),
                        fullscreen: true,
                    });
                    request.window.request_frame();
                }
                5..=6 => request.window.request_frame(),
                _ => handle.quit(),
            }

            false
        }),
    );

    h.run().expect("the run ends well");

    assert!(!kept.borrow().clone().expect("kept").is_fullscreen());
}
