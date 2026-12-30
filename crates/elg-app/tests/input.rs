//! What the user does with a window reaches its content, in order, as an event handler, on a platform
//! that is only data: the test says what the user did.

mod common;

use common::*;
use elg_app::{AppError, GesturePhase, InputEvent, Key, Modifiers, PointerButton, WindowDesc};
use elg_core::{AppCode, ErrorAction};
use elg_geometry::Rect;
use elg_platform::{Event, WindowId};
use elg_reactive::{Scope, State};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn desc() -> WindowDesc {
    WindowDesc::new("input").size(60, 40)
}

fn input(window: u32, event: InputEvent) -> Event {
    Event::Input {
        window: WindowId(window),
        event,
    }
}

fn moved(x: f32, y: f32) -> InputEvent {
    InputEvent::PointerMoved {
        position: (x, y),
        modifiers: Modifiers::default(),
        source: elg_app::PointerSource::Mouse,
    }
}

fn key(key: Key) -> InputEvent {
    InputEvent::Key {
        pressed: true,
        key,
        modifiers: Modifiers::default(),
        repeat: false,
    }
}

fn scroll(dx: f32, dy: f32, precise: bool, shift: bool) -> InputEvent {
    InputEvent::Scroll {
        position: (1.0, 2.0),
        dx,
        dy,
        precise,
        phase: GesturePhase::None,
        momentum: false,
        time: 0.0,
        modifiers: Modifiers {
            shift,
            ..Modifiers::default()
        },
    }
}

type Log = Rc<RefCell<Vec<String>>>;

#[test]
fn what_the_user_does_reaches_the_content_of_its_window_in_order_before_the_next_frame() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let (first, second): (Log, Log) = (Rc::default(), Rc::default());
    let (frames, heard) = (first.clone(), first.clone());
    let other = second.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, _| {
            frames.borrow_mut().push("frame".into());

            if number == 1 {
                control.send(input(1, moved(3.0, 4.0)));
                control.send(input(2, key(Key::Escape)));
                control.send(input(1, key(Key::Enter)));
                // Told of a window there is none of: nothing happens.
                control.send(input(9, key(Key::Tab)));
            } else {
                handle.quit();
            }

            false
        })
        .with_input(move |_, event| {
            heard.borrow_mut().push(format!("{event:?}"));

            true
        }),
    );

    h.app.window(
        desc(),
        Counting::new(Rc::default(), |_, _| false).with_input(move |_, event| {
            other.borrow_mut().push(format!("{event:?}"));

            false
        }),
    );

    // A run that does not build the frame the events asked for would wait for ever: this ends it.
    let send = h.control.sender();
    let over = Arc::new(AtomicBool::new(false));
    let ended = over.clone();

    let watchdog = std::thread::spawn(move || {
        let give_up = Instant::now() + Duration::from_secs(4);

        while !ended.load(Ordering::SeqCst) && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(20));
        }

        send(Event::Quit);
    });

    h.run().expect("the run ends well");

    over.store(true, Ordering::SeqCst);
    watchdog.join().unwrap();

    // Both events came in the turn, and then the frame they asked for.
    let first = first.borrow();

    assert_eq!(first.len(), 4, "{first:?}");
    assert_eq!(first[0], "frame");
    assert!(first[1].contains("PointerMoved"), "{first:?}");
    assert!(first[2].contains("Enter"), "{first:?}");
    assert_eq!(first[3], "frame");

    assert_eq!(second.borrow().len(), 1);
    assert!(second.borrow()[0].contains("Escape"));
}

#[test]
fn an_event_that_says_no_frame_is_needed_does_not_make_one() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let seen: Rc<Seen> = Rc::default();

    h.app.window(
        desc(),
        Counting::new(seen.clone(), move |_, _| {
            control.send(input(1, moved(1.0, 1.0)));
            control.send(Event::Quit);

            false
        })
        .with_input(|_, _| false),
    );

    h.run().expect("the run ends well");

    assert_eq!(seen.frames.borrow().len(), 1);
}

#[test]
fn a_wheel_that_is_not_fine_and_has_shift_held_scrolls_across() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let heard: Rc<RefCell<Vec<(f32, f32)>>> = Rc::default();
    let log = heard.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            // Swapped; not with Shift up, not for a fine wheel, not when it already goes across.
            control.send(input(1, scroll(0.0, 48.0, false, true)));
            control.send(input(1, scroll(0.0, 48.0, false, false)));
            control.send(input(1, scroll(0.0, 5.0, true, true)));
            control.send(input(1, scroll(7.0, 48.0, false, true)));
            control.send(Event::Quit);

            false
        })
        .with_input(move |_, event| {
            if let InputEvent::Scroll { dx, dy, .. } = event {
                log.borrow_mut().push((*dx, *dy));
            }

            false
        }),
    );

    h.run().expect("the run ends well");

    assert_eq!(
        *heard.borrow(),
        vec![(48.0, 0.0), (0.0, 48.0), (0.0, 5.0), (7.0, 48.0)]
    );
}

#[test]
fn a_handler_that_fails_goes_to_the_error_handler_and_the_events_after_it_still_come() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let heard: Log = Rc::default();
    let log = heard.clone();
    let errors: Rc<RefCell<Vec<(AppCode, bool)>>> = Rc::default();
    let seen_errors = errors.clone();

    h.app.on_error(move |error: &AppError| {
        seen_errors
            .borrow_mut()
            .push((error.code(), error.panicked()));

        ErrorAction::Resume
    });

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            control.send(input(1, key(Key::Escape)));
            control.send(input(1, key(Key::Enter)));
            control.send(Event::Quit);

            false
        })
        .with_input(move |_, event| {
            if matches!(
                event,
                InputEvent::Key {
                    key: Key::Escape,
                    ..
                }
            ) {
                panic!("the handler is broken");
            }

            log.borrow_mut().push(format!("{event:?}"));

            false
        }),
    );

    h.run().expect("the run ends well");

    assert_eq!(*errors.borrow(), vec![(AppCode::EventHandler, true)]);
    assert_eq!(heard.borrow().len(), 1);
    assert!(heard.borrow()[0].contains("Enter"));
}

#[test]
fn effects_that_read_what_a_handler_wrote_run_when_it_has_returned() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let log: Log = Rc::default();
    let scope = Rc::new(Scope::new());
    let state = State::new(0);
    let (effect_log, handler_log) = (log.clone(), log.clone());

    {
        scope.run(|| {
            elg_reactive::effect(move || {
                effect_log
                    .borrow_mut()
                    .push(format!("effect {}", state.get()));
            });
        });
    }

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            control.send(input(1, key(Key::Enter)));
            control.send(Event::Quit);

            false
        })
        .with_input(move |_, _| {
            handler_log.borrow_mut().push("handler".into());
            state.set(1);

            // Even a flush asked for by the handler waits until it has returned.
            elg_reactive::flush_effects();
            handler_log.borrow_mut().push("handler done".into());

            false
        }),
    );

    h.run().expect("the run ends well");

    drop(scope);

    assert_eq!(
        *log.borrow(),
        vec!["effect 0", "handler", "handler done", "effect 1"]
    );
}

#[test]
fn text_input_asked_for_reaches_the_platform_in_order_and_not_for_a_window_that_has_closed() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let kept: Rc<RefCell<Option<elg_app::WindowHandle>>> = Rc::default();
    let keep = kept.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            *keep.borrow_mut() = Some(request.window.clone());

            if number == 1 {
                request.window.start_text_input(true);
                request
                    .window
                    .set_text_input_area(Rect::new(1.0, 2.0, 30.0, 10.0), 4.0);
                request.window.stop_text_input();
                control.send(Event::Quit);
            }

            false
        }),
    );

    h.run().expect("the run ends well");

    assert_eq!(
        *h.control.log(WindowId(1)).text_input.borrow(),
        vec![
            "start true".to_owned(),
            "area (1.0, 2.0, 30.0, 10.0) 4".to_owned(),
            "stop".to_owned()
        ]
    );

    // The window is gone with the run.
    kept.borrow()
        .as_ref()
        .expect("kept")
        .start_text_input(false);

    assert_eq!(h.control.log(WindowId(1)).text_input.borrow().len(), 3);
}

#[test]
fn button_events_carry_what_they_were_given() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let control = h.control.clone();
    let heard: Rc<RefCell<Vec<InputEvent>>> = Rc::default();
    let log = heard.clone();
    let press = InputEvent::PointerButton {
        pressed: true,
        position: (5.5, 6.5),
        button: PointerButton::Middle,
        clicks: 2,
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
        source: elg_app::PointerSource::Mouse,
    };
    let sent = press.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            control.send(input(1, sent.clone()));
            control.send(Event::Quit);

            false
        })
        .with_input(move |_, event| {
            log.borrow_mut().push(event.clone());

            false
        }),
    );

    h.run().expect("the run ends well");

    assert_eq!(*heard.borrow(), vec![press]);
}

#[test]
fn a_window_puts_text_on_the_clipboard_and_reads_it_and_a_failure_is_not_fatal() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let sender = h.control.sender();
    let read: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
    let reads = read.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, _| {
            if number == 1 {
                control.send(input(1, key(Key::Tab)));
            } else if number == 2 {
                control.clipboard.set_fails(true);
                control.send(input(1, key(Key::Tab)));
            } else {
                handle.quit();
            }

            false
        })
        .with_input(move |window, event| {
            if matches!(event, InputEvent::Key { .. }) {
                window.clipboard().set_text("first");
                window.clipboard().set_text("copied");
                reads.borrow_mut().push(window.clipboard().text());
                sender(Event::Wake);
            }

            true
        }),
    );

    let send = h.control.sender();
    let watchdog = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    h.run().expect("the run ends well");

    drop(watchdog);

    // What was put there is what is read, and a platform that cannot neither takes nor gives text
    // and does not end the run.
    assert_eq!(h.control.clipboard.written(), ["first", "copied"]);
    assert_eq!(*read.borrow(), [Some("copied".to_owned()), None]);
}
