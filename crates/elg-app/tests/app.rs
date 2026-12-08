//! An app run for real on a platform that is only data: its windows, frames, callbacks and errors.

mod common;

use common::*;
use elg_app::{AppError, WindowDesc};
use elg_core::{AppCode, ErrorAction, ErrorKind};
use elg_platform::WindowId;
use std::cell::RefCell;
use std::rc::Rc;

fn desc() -> WindowDesc {
    WindowDesc::new("test").size(60, 40)
}

#[test]
fn the_first_frame_is_in_the_window_before_it_is_shown_and_the_run_ends_when_the_app_quits() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let handle = h.app.handle();

    h.app.window(
        desc(),
        Counting::new(seen.clone(), move |_, _| {
            handle.quit();

            false
        }),
    );

    let result = h.run();

    assert!(result.is_ok(), "{result:?}");
    assert!(!seen.frames.borrow().is_empty());

    let log = h.control.log(WindowId(1));

    assert!(log.shown.get());
    assert!(
        log.images_when_shown.get().unwrap_or(0) >= 1,
        "shown with an image in it: {:?}",
        log.images_when_shown.get()
    );
    assert_eq!(*h.control.destroyed.borrow(), vec![WindowId(1)]);
}

#[test]
fn a_window_that_changes_size_gets_a_frame_of_the_size_it_has() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let handle = h.app.handle();
    let control = h.control.clone();

    h.app.window(
        desc(),
        Counting::new(seen.clone(), move |number, request| {
            if number == 1 {
                control.resize(WindowId(1), (90, 50));
            }

            if request.pixel_size == (90, 50) {
                handle.quit();
            }

            false
        }),
    );

    assert!(h.run().is_ok());

    let frames = seen.frames.borrow();

    assert_eq!(frames[0].2, (60, 40));
    assert_eq!(frames.last().unwrap().2, (90, 50));
    // The frame of the new size was built; whether it was shown before the run ended depends on
    // how soon it was drawn, which is not promised.
    assert!(h.images(1) >= 1);
}

#[test]
fn a_callback_asked_for_a_frame_hears_that_it_was_presented_and_one_asked_from_it_is_asked_later() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let heard: Rc<RefCell<Vec<(&str, bool)>>> = Rc::default();
    let handle = h.app.handle();
    let inside = heard.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            if number == 1 {
                let window = request.window.clone();
                let first = inside.clone();
                let second = inside.clone();
                let quit = handle.clone();

                request.window.on_presented(move |presented| {
                    first.borrow_mut().push(("first", presented));

                    // Asked from a callback, it is called in a later turn.
                    window.on_presented(move |presented| {
                        second.borrow_mut().push(("second", presented));
                        quit.quit();
                    });
                });
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(*heard.borrow(), vec![("first", true), ("second", true)]);
}

#[test]
fn an_error_in_content_is_reported_to_the_handler_and_the_app_goes_on() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let heard: Rc<RefCell<Vec<(AppCode, bool, String)>>> = Rc::default();
    let handle = h.app.handle();
    let log = heard.clone();

    h.app.on_error(move |error: &AppError| {
        log.borrow_mut()
            .push((error.code(), error.panicked(), error.message().to_owned()));

        ErrorAction::Resume
    });

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            request.window.request_frame();

            match number {
                2 => panic!("the content is broken"),
                4.. => handle.quit(),
                _ => {}
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(
        *heard.borrow(),
        vec![(AppCode::Body, true, "the content is broken".to_owned())]
    );
}

#[test]
fn a_handler_that_quits_ends_the_run_with_a_panic_raised_again_or_an_error_returned() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    // A plain panic comes out of the run.
    let mut h = Harness::new();

    h.app.on_error(|_| ErrorAction::Quit);
    h.app.window(
        desc(),
        Counting::new(Rc::default(), |_, _| panic!("the content panics")),
    );

    let raised = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.run()));
    let payload = raised.expect_err("the panic comes out");

    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the content panics"));

    // One of Elegance's own errors is returned.
    let mut h = Harness::new();

    h.app.on_error(|_| ErrorAction::Quit);
    h.app.window(
        desc(),
        Counting::new(Rc::default(), |_, _| elg_core::throw_usage("used wrongly")),
    );

    let error = h.run().expect_err("an error");

    assert_eq!(error.kind(), ErrorKind::Usage);
    assert_eq!(error.message(), "used wrongly");
}
