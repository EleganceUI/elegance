//! An app that is asked before a window of it closes, and before it quits, on a platform that is only data.

mod common;

use common::*;
use elg_app::{CloseAnswer, CloseRequest, WindowDesc};
use elg_platform::{Event, WindowId};
use std::cell::RefCell;
use std::rc::Rc;

fn desc(title: &str) -> WindowDesc {
    WindowDesc::new(title).size(60, 40)
}

type Asked = Rc<RefCell<Vec<CloseRequest>>>;

/// What an app was asked, as `(whether of a window, whether the app would end)`.
fn told(asked: &Asked) -> Vec<(bool, bool)> {
    asked
        .borrow()
        .iter()
        .map(|request| (request.window().is_some(), request.ends_app()))
        .collect()
}

/// Has the app answer `answer` to everything, and keeps what it was asked.
fn answering(h: &Harness, answer: CloseAnswer) -> Asked {
    let asked: Asked = Rc::default();
    let log = asked.clone();

    h.app.on_close_request(move |request| {
        log.borrow_mut().push(request.clone());

        answer
    });

    asked
}

#[test]
fn a_window_stays_until_the_app_agrees_that_it_closes() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let asked = answering(&h, CloseAnswer::Stay);
    let control = h.control.clone();
    let (heard, still_open) = (asked.clone(), Rc::new(RefCell::new(false)));
    let stayed = still_open.clone();

    h.app.window(
        desc("only"),
        Counting::new(Rc::default(), move |number, request| {
            request.window.request_frame();

            match number {
                1 => control.send(Event::CloseRequested(WindowId(1))),
                // Frames after it was asked: it is still there.
                10 => {
                    *stayed.borrow_mut() = control.destroyed.borrow().is_empty();

                    let request = heard.borrow()[0].clone();

                    request.proceed();
                }
                _ => {}
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert!(*still_open.borrow());
    // Asked once: neither the agreement nor the end of the app that it brings is asked about.
    assert_eq!(told(&asked), vec![(true, true)]);
    assert_eq!(*h.control.destroyed.borrow(), vec![WindowId(1)]);
}

#[test]
fn an_app_goes_on_until_it_agrees_to_quit() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let asked = answering(&h, CloseAnswer::Stay);
    let handle = h.app.handle();
    let heard = asked.clone();

    h.app.window(
        desc("only"),
        Counting::new(Rc::default(), move |number, request| {
            request.window.request_frame();

            match number {
                1 | 10 => handle.quit(),
                20 => {
                    let request = heard.borrow()[1].clone();

                    request.proceed();
                }
                _ => {}
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(told(&asked), vec![(false, true), (false, true)]);
}

#[test]
fn an_app_that_lets_a_window_go_is_told_whether_it_is_the_last_one() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let asked = answering(&h, CloseAnswer::Proceed);
    let control = h.control.clone();

    h.app.window(
        desc("first"),
        Counting::new(Rc::default(), move |_, request| {
            request.window.request_frame();

            if control.destroyed.borrow().contains(&WindowId(2)) {
                request.window.close();
            }

            false
        }),
    );
    h.app.window(
        desc("second"),
        Counting::new(Rc::default(), |number, request| {
            if number == 1 {
                request.window.close();
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(told(&asked), vec![(true, false), (true, true)]);
    assert_eq!(
        *h.control.destroyed.borrow(),
        vec![WindowId(2), WindowId(1)]
    );
}

#[test]
fn an_app_that_cannot_answer_is_not_kept_open() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    h.app.on_error(|_| elg_core::ErrorAction::Resume);
    h.app
        .on_close_request(|_| panic!("the handler of the test fails"));

    h.app.window(
        desc("only"),
        Counting::new(Rc::default(), |number, request| {
            if number == 1 {
                request.window.close();
            }

            false
        }),
    );

    assert!(h.run().is_ok());
}

#[test]
fn a_system_that_ends_the_app_hears_what_the_app_answers() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let asked = answering(&h, CloseAnswer::Stay);
    let control = h.control.clone();
    let heard = asked.clone();
    let answers: Rc<RefCell<Vec<bool>>> = Rc::default();
    let log = answers.clone();

    h.app.window(
        desc("only"),
        Counting::new(Rc::default(), move |number, request| {
            request.window.request_frame();

            if number == 1 {
                let may_quit = control.may_quit.borrow().clone();

                log.borrow_mut()
                    .push(may_quit.expect("the run told the platform what to ask")());
            } else if number == 10 {
                let request = heard.borrow()[0].clone();

                request.proceed();
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(*answers.borrow(), vec![false]);
    assert_eq!(told(&asked), vec![(false, true)]);

    // With no app there is nobody to ask.
    let may_quit = h.control.may_quit.borrow().clone().unwrap();

    drop(h);

    assert!(may_quit());
}

#[test]
fn an_app_that_agrees_to_quit_is_not_asked_about_its_windows_too() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let asked = answering(&h, CloseAnswer::Proceed);
    let handle = h.app.handle();

    h.app.window(
        desc("only"),
        Counting::new(Rc::default(), move |number, request| {
            if number == 1 {
                handle.quit();
                request.window.close();
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(told(&asked), vec![(false, true)]);
}

#[test]
fn an_app_whose_last_window_closes_is_not_asked_whether_it_quits_too() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let asked = answering(&h, CloseAnswer::Proceed);
    let (handle, control) = (h.app.handle(), h.control.clone());

    h.app.window(
        desc("only"),
        Counting::new(Rc::default(), move |number, _| {
            if number == 1 {
                handle.quit();
                control.send(Event::CloseRequested(WindowId(1)));
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(told(&asked), vec![(true, true)]);
}
