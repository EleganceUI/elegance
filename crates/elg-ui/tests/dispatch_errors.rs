//! What happens when a handler of events panics: the event ends there, the press it was in ends
//! with it, and the panic is reported as that of an event handler.

mod common;

use common::{Window, square};
use elg_core::{AppCode, ErrorAction, begin_app_errors, end_app_errors, handle_app_errors};
use elg_ui::{EventExt, HStack, LayoutExt, PointerKind, View};
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

/// A view that takes the press, and panics on the move that follows it.
fn throwing(log: &Log) -> Window {
    let log = log.clone();

    Window::new(square().on_pointer(move |event| {
        log.borrow_mut().push(format!("{:?}", event.kind));

        if event.kind == PointerKind::Move {
            panic!("a move went wrong");
        }

        event.kind == PointerKind::Down
    }))
}

fn reports() -> Vec<(String, AppCode)> {
    let mut seen = Vec::new();

    handle_app_errors(&mut |exception, code| {
        seen.push((exception.message(), code));

        ErrorAction::Resume
    });

    seen
}

#[test]
fn a_handler_that_panics_in_a_press_ends_the_press_and_is_reported_as_an_event_handler() {
    begin_app_errors();

    let log: Log = Rc::default();
    let mut window = throwing(&log);

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.move_to(60.0, 50.0);

    // The press ended: the handler that had it heard so, and hears nothing more of it.
    assert!(window.events.consumed());

    window.move_to(70.0, 50.0);
    window.up(70.0, 50.0);

    assert_eq!(
        *log.borrow(),
        ["Hover", "Down", "Move", "Cancel"],
        "the release goes to no handler"
    );
    assert_eq!(
        reports(),
        [("a move went wrong".to_owned(), AppCode::EventHandler)]
    );

    end_app_errors();
}

#[test]
fn a_new_press_after_one_a_handler_panicked_in_goes_to_the_handlers_again() {
    begin_app_errors();

    let log: Log = Rc::default();
    let mut window = throwing(&log);

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.move_to(60.0, 50.0);
    window.up(60.0, 50.0);

    log.borrow_mut().clear();
    window.down(50.0, 50.0);

    assert_eq!(*log.borrow(), ["Down"]);

    end_app_errors();
}

#[test]
fn the_panic_goes_on_to_the_caller_outside_an_app_run_after_the_press_has_ended() {
    let log: Log = Rc::default();
    let mut window = throwing(&log);

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    let result = catch_unwind(AssertUnwindSafe(|| window.move_to(60.0, 50.0)));

    assert!(result.is_err());
    assert_eq!(*log.borrow(), ["Hover", "Down", "Move", "Cancel"]);
}

#[test]
fn a_handler_that_panics_counts_as_having_handled_the_event() {
    begin_app_errors();

    let mut window = Window::new(square().on_pointer(|_| panic!("always")));

    window.move_to(50.0, 50.0);

    assert!(window.events.consumed());

    end_app_errors();
}

#[test]
fn a_handler_that_panics_is_no_reason_for_the_event_after_it_to_be_lost() {
    begin_app_errors();

    let seen = Rc::new(RefCell::new(0));
    let mut window = Window::new(square().on_pointer({
        let seen = seen.clone();

        move |_| {
            *seen.borrow_mut() += 1;

            if *seen.borrow() == 1 {
                panic!("only the first");
            }

            false
        }
    }));

    window.move_to(50.0, 50.0);
    window.move_to(51.0, 50.0);

    assert_eq!(*seen.borrow(), 2);
    assert!(!window.events.consumed());

    end_app_errors();
}

#[test]
fn a_press_that_begins_while_an_earlier_one_has_no_release_stops_when_hover_panics() {
    begin_app_errors();

    let log: Log = Rc::default();
    let mut window = Window::fill(
        elg_ui::HStack::new()
            .spacing(0.0)
            .child(
                square()
                    .on_pointer(|event| event.kind == PointerKind::Down)
                    .frame(20.0, 20.0),
            )
            .child(
                square()
                    .on_hover_change(|_| panic!("a hover went wrong"))
                    .on_pointer({
                        let log = log.clone();

                        move |event| {
                            log.borrow_mut().push(format!("{:?}", event.kind));

                            false
                        }
                    })
                    .frame(20.0, 20.0),
            ),
    );

    window.down(10.0, 10.0);
    // The release never came. The next press enters a view whose hover handler panics.
    window.down(30.0, 10.0);

    assert!(log.borrow().is_empty(), "{log:?}");

    end_app_errors();
}

#[test]
fn a_handler_of_hover_that_panics_as_a_press_ends_leaves_the_moves_after_it() {
    begin_app_errors();

    let moves = Rc::new(Cell::new(0));
    let moved = moves.clone();
    let half = |view: View| view.frame(25.0, 50.0);
    let mut window = Window::new(
        HStack::new()
            .spacing(0.0)
            .child(half(square().on_click(|_| {})))
            .child(half(
                square().on_hover_change(|_| panic!("a hover went wrong")),
            ))
            .on_pointer(move |event| {
                moved.set(moved.get() + i32::from(event.kind == PointerKind::Hover));

                false
            }),
    );

    window.move_to(30.0, 50.0);
    window.down(30.0, 50.0);
    window.move_to(60.0, 50.0);
    window.up(60.0, 50.0);

    assert_eq!(reports().len(), 1, "the hover panicked");

    let before = moves.get();

    window.move_to(62.0, 50.0);

    assert_eq!(moves.get(), before + 1);

    end_app_errors();
}
