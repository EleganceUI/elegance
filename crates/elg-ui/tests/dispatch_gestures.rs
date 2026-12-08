//! Gestures that views recognize: the cases of the C++ gesture and disabled tests that do not need
//! controls, with time stepped by hand, and what the C++ dispatcher does with them that they do
//! not pin down.

mod common;

use common::{Clock, Window, square};
use elg_core::{begin_app_errors, end_app_errors};
use elg_geometry::Point;
use elg_platform::GesturePhase;
use elg_reactive::State;
use elg_ui::{
    DragEvent, DragGesture, DragOptions, EventExt, GestureOptions, GesturePriority,
    LongPressGesture, LongPressOptions, MagnifyEvent, MagnifyGesture, PointerKind, ViewExt,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

fn push(log: &Log, text: &str) {
    log.borrow_mut().push(text.to_owned());
}

/// A drag that logs what it hears, and keeps the last event.
fn recording_drag(
    options: DragOptions,
    log: &Log,
    last: &Rc<RefCell<Option<DragEvent>>>,
) -> DragGesture {
    let (began, changed, ended, cancelled) = (log.clone(), log.clone(), log.clone(), log.clone());
    let (for_changed, for_ended) = (last.clone(), last.clone());

    DragGesture::with_options(options)
        .on_began(move |_| push(&began, "began"))
        .on_changed(move |event| {
            push(&changed, "changed");
            *for_changed.borrow_mut() = Some(*event);
        })
        .on_ended(move |event| {
            push(&ended, "ended");
            *for_ended.borrow_mut() = Some(*event);
        })
        .on_cancelled(move || push(&cancelled, "cancelled"))
}

fn options(minimum_distance: f32) -> DragOptions {
    DragOptions {
        minimum_distance,
        ..DragOptions::default()
    }
}

/// A handler that tracks the pointer itself, as a slider does: it takes everything but hover.
fn tracking(
    tracked: &Rc<RefCell<Vec<PointerKind>>>,
) -> impl Fn(&elg_ui::PointerEvent) -> bool + 'static {
    let tracked = tracked.clone();

    move |event| {
        tracked.borrow_mut().push(event.kind);

        event.kind != PointerKind::Hover
    }
}

fn drag_across(window: &mut Window) {
    window.move_to(30.0, 30.0);
    window.down(30.0, 30.0);
    window.move_to(60.0, 30.0);
    window.up(60.0, 30.0);
}

#[test]
fn a_drag_begins_after_its_minimum_distance_and_reports_where_it_went() {
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(square().recognize(recording_drag(options(5.0), &log, &last)));

    window.move_to(30.0, 30.0);
    window.down(30.0, 30.0);
    // Not far enough yet.
    window.move_to(32.0, 31.0);

    assert!(log.borrow().is_empty());

    window.move_to(40.0, 30.0);
    // Outside the view, and still the drag's.
    window.move_to(90.0, 90.0);
    window.up(90.0, 90.0);

    assert_eq!(*log.borrow(), ["began", "changed", "changed", "ended"]);

    let last: DragEvent = last.borrow().expect("an event");

    assert_eq!(last.start_location, Point::new(5.0, 5.0));
    assert_eq!(last.location, Point::new(65.0, 65.0));
    assert_eq!(last.translation, Point::new(60.0, 60.0));
}

#[test]
fn a_drag_with_no_minimum_distance_begins_on_the_press() {
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(square().recognize(recording_drag(options(0.0), &log, &last)));

    window.move_to(30.0, 30.0);
    window.down(30.0, 30.0);

    assert_eq!(*log.borrow(), ["began", "changed"]);
}

#[test]
fn a_drag_takes_only_presses_of_its_button() {
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(square().recognize(recording_drag(options(0.0), &log, &last)));

    window.move_to(30.0, 30.0);
    window.button(
        PointerKind::Down,
        30.0,
        30.0,
        elg_platform::PointerButton::Right,
        1,
    );

    assert!(log.borrow().is_empty());
}

#[test]
fn a_drag_that_starts_on_a_click_handler_cancels_the_click() {
    let (pressed, clicked, dragged) = (
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
    );
    let mut window = Window::new(
        elg_ui::VStack::new()
            .child(square().frame(50.0, 25.0).on_activate({
                let pressed = pressed.clone();

                move || pressed.set(pressed.get() + 1)
            }))
            .child(square().frame(50.0, 25.0))
            .spacing(0.0)
            .on_click({
                let clicked = clicked.clone();

                move |_| clicked.set(clicked.get() + 1)
            })
            .on_drag({
                let dragged = dragged.clone();

                move |_| dragged.set(dragged.get() + 1)
            }),
    );

    // Clicks still work: the control, then the rest of the card.
    window.click(50.0, 30.0);
    window.click(50.0, 65.0);

    assert_eq!((pressed.get(), clicked.get()), (1, 1));

    // Drags do not click.
    for (x, y) in [(50.0, 30.0), (50.0, 65.0)] {
        window.move_to(x, y);
        window.down(x, y);
        window.move_to(x + 20.0, y);
        window.up(x + 20.0, y);
    }

    assert_eq!((pressed.get(), clicked.get(), dragged.get()), (1, 1, 2));
}

#[test]
fn a_handler_that_keeps_its_press_is_not_taken_over_by_gestures_around_it() {
    let tracked = Rc::new(RefCell::new(Vec::new()));
    let dragged = Rc::new(Cell::new(0));
    let mut window = Window::new(square().on_pointer(tracking(&tracked)).on_drag({
        let dragged = dragged.clone();

        move |_| dragged.set(dragged.get() + 1)
    }));

    drag_across(&mut window);

    assert_eq!(dragged.get(), 0);
    assert_eq!(tracked.borrow().last(), Some(&PointerKind::Up));
}

#[test]
fn a_gesture_inside_a_handler_that_keeps_its_press_wins() {
    let tracked = Rc::new(RefCell::new(Vec::new()));
    let dragged = Rc::new(Cell::new(0));
    let mut window = Window::new(
        square()
            .on_drag({
                let dragged = dragged.clone();

                move |_| dragged.set(dragged.get() + 1)
            })
            .on_pointer(tracking(&tracked)),
    );

    drag_across(&mut window);

    assert_eq!(dragged.get(), 1);
    assert_eq!(tracked.borrow().last(), Some(&PointerKind::Cancel));
}

#[test]
fn a_long_press_fires_once_held_and_the_click_does_not() {
    let clock = Clock::start();
    let (long_pressed, clicked) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let pressing = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(
        square()
            .recognize(LongPressGesture::with_options(
                {
                    let long_pressed = long_pressed.clone();

                    move || long_pressed.set(long_pressed.get() + 1)
                },
                LongPressOptions {
                    duration: 0.02,
                    pressing: Some(Rc::new({
                        let pressing = pressing.clone();

                        move |held| pressing.borrow_mut().push(held)
                    })),
                    ..LongPressOptions::default()
                },
            ))
            .on_click({
                let clicked = clicked.clone();

                move |_| clicked.set(clicked.get() + 1)
            }),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    assert_eq!(window.events.next_deadline(), Some(1000.02));

    clock.advance(0.04);
    window.events.tick();

    assert_eq!(long_pressed.get(), 1);

    window.up(50.0, 50.0);

    assert_eq!(clicked.get(), 0);
    assert_eq!(*pressing.borrow(), [true, false]);
    assert_eq!(window.events.next_deadline(), None);

    // Released early: a click.
    window.click(50.0, 50.0);

    assert_eq!((long_pressed.get(), clicked.get()), (1, 1));

    // Wandered off: neither.
    window.down(50.0, 50.0);
    window.move_to(50.0, 75.0);
    clock.advance(0.04);
    window.events.tick();
    window.up(50.0, 75.0);

    assert_eq!(long_pressed.get(), 1);
}

#[test]
fn a_long_press_that_came_due_fires_on_the_release_even_before_a_tick() {
    let clock = Clock::start();
    let (long_pressed, clicked) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut window = Window::new(
        square()
            .recognize(LongPressGesture::with_options(
                {
                    let long_pressed = long_pressed.clone();

                    move || long_pressed.set(long_pressed.get() + 1)
                },
                LongPressOptions {
                    duration: 0.01,
                    ..LongPressOptions::default()
                },
            ))
            .on_click({
                let clicked = clicked.clone();

                move |_| clicked.set(clicked.get() + 1)
            }),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    clock.advance(0.03);
    window.up(50.0, 50.0);

    assert_eq!((long_pressed.get(), clicked.get()), (1, 0));
}

#[test]
fn trackpad_gestures_call_the_callbacks_of_their_phases() {
    let calls: Log = Rc::default();
    let mut window = Window::new(
        square().recognize(
            MagnifyGesture::new()
                .on_began({
                    let calls = calls.clone();

                    move |_: &MagnifyEvent| push(&calls, "began")
                })
                .on_changed({
                    let calls = calls.clone();

                    move |event| push(&calls, &event.scale.to_string())
                })
                .on_ended({
                    let calls = calls.clone();

                    move |_| push(&calls, "ended")
                }),
        ),
    );

    window.move_to(50.0, 50.0);

    for (delta, phase) in [
        (1.0, GesturePhase::Began),
        (2.0, GesturePhase::Changed),
        (1.0, GesturePhase::Ended),
    ] {
        window.events.magnify(MagnifyEvent {
            location: Point::new(50.0, 50.0),
            scale: 1.0,
            delta,
            phase,
        });
    }

    assert_eq!(*calls.borrow(), ["began", "2", "ended"]);
}

#[test]
fn a_high_priority_gesture_goes_before_the_gestures_inside_it() {
    for high in [false, true] {
        let (inner, outer) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let priority = if high {
            GesturePriority::High
        } else {
            GesturePriority::Normal
        };
        let mut window = Window::new(
            square()
                .on_drag({
                    let inner = inner.clone();

                    move |_| inner.set(inner.get() + 1)
                })
                .recognize_with(
                    DragGesture::new().on_changed({
                        let outer = outer.clone();

                        move |_| outer.set(outer.get() + 1)
                    }),
                    GestureOptions {
                        priority,
                        simultaneous: false,
                    },
                ),
        );

        drag_across(&mut window);

        if high {
            assert!(inner.get() == 0 && outer.get() > 0, "the outer one wins");
        } else {
            assert!(inner.get() > 0 && outer.get() == 0, "the inner one wins");
        }
    }
}

#[test]
fn a_high_priority_gesture_takes_presses_from_handlers_that_keep_them() {
    let tracked = Rc::new(RefCell::new(Vec::new()));
    let dragged = Rc::new(Cell::new(0));
    let mut window = Window::new(square().on_pointer(tracking(&tracked)).recognize_with(
        DragGesture::new().on_changed({
            let dragged = dragged.clone();

            move |_| dragged.set(dragged.get() + 1)
        }),
        GestureOptions {
            priority: GesturePriority::High,
            simultaneous: false,
        },
    ));

    drag_across(&mut window);

    assert!(dragged.get() > 0);
    assert_eq!(tracked.borrow().last(), Some(&PointerKind::Cancel));
}

fn began_and_ended(log: &Log) -> DragGesture {
    let (began, ended) = (log.clone(), log.clone());

    DragGesture::new()
        .on_began(move |_| push(&began, "began"))
        .on_ended(move |_| push(&ended, "ended"))
}

#[test]
fn a_simultaneous_gesture_runs_beside_a_gesture_that_takes_the_press() {
    let (inner, outer): (Log, Log) = (Rc::default(), Rc::default());
    let mut window = Window::new(square().recognize(began_and_ended(&inner)).recognize_with(
        began_and_ended(&outer),
        GestureOptions {
            priority: GesturePriority::Normal,
            simultaneous: true,
        },
    ));

    drag_across(&mut window);

    assert_eq!(*inner.borrow(), ["began", "ended"]);
    assert_eq!(*outer.borrow(), ["began", "ended"]);
}

#[test]
fn a_simultaneous_gesture_runs_beside_a_handler_that_keeps_its_press_which_is_not_cancelled() {
    let outer: Log = Rc::default();
    let tracked = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(square().on_pointer(tracking(&tracked)).recognize_with(
        began_and_ended(&outer),
        GestureOptions {
            priority: GesturePriority::Normal,
            simultaneous: true,
        },
    ));

    drag_across(&mut window);

    assert_eq!(*outer.borrow(), ["began", "ended"]);
    assert_eq!(tracked.borrow().last(), Some(&PointerKind::Up));
}

#[test]
fn a_drag_that_is_held_first_begins_once_held_and_lets_early_moves_go() {
    let clock = Clock::start();
    let log: Log = Rc::default();
    let last = Rc::default();
    let clicked = Rc::new(Cell::new(0));
    let hold = DragOptions {
        hold: 0.02,
        ..DragOptions::default()
    };
    let mut window = Window::new(
        square()
            .on_click({
                let clicked = clicked.clone();

                move |_| clicked.set(clicked.get() + 1)
            })
            .recognize(recording_drag(hold, &log, &last)),
    );

    // Moved before the hold: not a drag, so the press stays a click.
    window.move_to(30.0, 30.0);
    window.down(30.0, 30.0);
    window.move_to(50.0, 30.0);
    clock.advance(0.04);
    window.events.tick();
    window.up(50.0, 30.0);

    assert!(log.borrow().is_empty());
    assert_eq!(clicked.get(), 1);

    // Held: begins where it is, with no translation, then follows the pointer.
    window.move_to(30.0, 30.0);
    window.down(30.0, 30.0);
    // Within the tolerance.
    window.move_to(33.0, 30.0);
    clock.advance(0.04);
    window.events.tick();

    assert_eq!(*log.borrow(), ["began", "changed"]);
    assert_eq!(last.borrow().expect("an event").translation.x, 0.0);

    window.move_to(53.0, 30.0);

    assert_eq!(last.borrow().expect("an event").translation.x, 20.0);

    window.up(53.0, 30.0);

    assert_eq!(log.borrow().last().map(String::as_str), Some("ended"));
    assert_eq!(clicked.get(), 1, "the drag took this press");
}

#[test]
fn a_drag_says_how_fast_the_pointer_moved_in_the_last_moments() {
    let clock = Clock::start();
    let last = Rc::default();
    let log: Log = Rc::default();
    let mut window = Window::new(square().recognize(recording_drag(options(0.0), &log, &last)));

    window.move_to(30.0, 30.0);
    window.down(30.0, 30.0);
    clock.advance(0.05);
    window.move_to(40.0, 30.0);

    let velocity = last.borrow().expect("an event").velocity;

    assert!((velocity.x - 200.0).abs() < 0.01, "{velocity:?}");

    // What is older than a tenth of a second is forgotten.
    clock.advance(0.2);
    window.move_to(50.0, 30.0);

    let velocity = last.borrow().expect("an event").velocity;

    assert!((velocity.x - 50.0).abs() < 0.01, "{velocity:?}");
}

#[test]
fn disabling_a_view_cancels_its_drag_and_a_disabled_view_does_not_start_one() {
    let off = State::new(false);
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(
        square()
            .recognize(recording_drag(options(4.0), &log, &last))
            .disabled({
                let off = off.clone();

                move || off.get()
            }),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.move_to(70.0, 50.0);

    assert_eq!(*log.borrow(), ["began", "changed"]);

    off.set(true);
    window.frame();

    assert_eq!(*log.borrow(), ["began", "changed", "cancelled"]);

    window.move_to(80.0, 50.0);
    window.up(80.0, 50.0);

    assert_eq!(log.borrow().len(), 3);

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.move_to(70.0, 50.0);
    window.up(70.0, 50.0);

    assert_eq!(log.borrow().len(), 3);
}

#[test]
fn a_drag_whose_view_goes_while_it_is_going_is_cancelled_and_one_only_watching_just_ends() {
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(square().recognize(recording_drag(options(4.0), &log, &last)));

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    let view = window.targets_at(50.0, 50.0)[0].id();

    // It was only watching.
    window.tree.remove(view);
    window.changed();
    window.up(50.0, 50.0);

    assert!(log.borrow().is_empty());

    let log: Log = Rc::default();
    let mut window = Window::new(square().recognize(recording_drag(options(4.0), &log, &last)));

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.move_to(70.0, 50.0);

    let view = window.targets_at(70.0, 50.0)[0].id();

    window.tree.remove(view);
    window.changed();

    assert_eq!(*log.borrow(), ["began", "changed", "cancelled"]);
}

#[test]
fn a_companion_that_was_recognizing_is_cancelled_when_its_view_is_disabled() {
    let off = State::new(false);
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(
        square()
            .recognize_with(
                recording_drag(options(4.0), &log, &last),
                GestureOptions {
                    priority: GesturePriority::Normal,
                    simultaneous: true,
                },
            )
            .disabled({
                let off = off.clone();

                move || off.get()
            }),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.move_to(70.0, 50.0);
    off.set(true);
    window.frame();

    assert_eq!(*log.borrow(), ["began", "changed", "cancelled"]);
}

#[test]
fn a_gesture_that_panics_ends_the_press_and_later_presses_go_on() {
    begin_app_errors();

    let thrown = Rc::new(Cell::new(true));
    let log: Log = Rc::default();
    let mut window = Window::new(
        square().recognize(
            DragGesture::new()
                .on_began({
                    let thrown = thrown.clone();

                    move |_| {
                        if thrown.replace(false) {
                            panic!("a drag went wrong");
                        }
                    }
                })
                .on_ended({
                    let log = log.clone();

                    move |_| push(&log, "ended")
                }),
        ),
    );

    drag_across(&mut window);

    assert!(log.borrow().is_empty());

    drag_across(&mut window);

    assert_eq!(*log.borrow(), ["ended"]);

    end_app_errors();
}

#[test]
fn a_gesture_that_was_only_watching_when_its_view_was_disabled_starts_over_when_it_is_enabled() {
    let off = State::new(false);
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(
        square()
            .recognize(recording_drag(options(4.0), &log, &last))
            .disabled({
                let off = off.clone();

                move || off.get()
            }),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    off.set(true);
    window.frame();
    off.set(false);
    window.frame();
    window.move_to(70.0, 50.0);

    assert!(log.borrow().is_empty(), "it did not see the press whole");
}

#[test]
fn a_press_and_a_drag_leave_nothing_to_wait_for_after_the_release() {
    let clock = Clock::start();
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(
        square()
            .recognize(recording_drag(
                DragOptions {
                    hold: 1.0,
                    ..DragOptions::default()
                },
                &log,
                &last,
            ))
            .recognize(LongPressGesture::new(|| {})),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    assert!(window.events.next_deadline().is_some());

    window.up(50.0, 50.0);

    assert_eq!(window.events.next_deadline(), None);

    clock.advance(5.0);

    assert!(!window.events.tick());
}

/// A long press that says when it is being held, and what it logs.
fn pressing_long_press(log: &Rc<RefCell<Vec<bool>>>) -> LongPressGesture {
    let log = log.clone();

    LongPressGesture::with_options(
        || {},
        LongPressOptions {
            pressing: Some(Rc::new(move |held| log.borrow_mut().push(held))),
            ..LongPressOptions::default()
        },
    )
}

#[test]
fn the_gestures_that_lose_a_press_start_over_at_once() {
    let held = Rc::new(RefCell::new(Vec::new()));
    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(
        square()
            .recognize(recording_drag(options(4.0), &log, &last))
            .recognize(pressing_long_press(&held)),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    assert_eq!(*held.borrow(), [true]);

    window.move_to(70.0, 50.0);

    assert_eq!(*log.borrow(), ["began", "changed"]);
    assert_eq!(*held.borrow(), [true, false], "before the release");
}

#[test]
fn a_gesture_watching_a_press_of_a_view_that_is_disabled_or_goes_starts_over() {
    let off = State::new(false);
    let held = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(square().recognize(pressing_long_press(&held)).disabled({
        let off = off.clone();

        move || off.get()
    }));

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    off.set(true);
    window.frame();

    assert_eq!(*held.borrow(), [true, false]);

    let held = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(square().recognize(pressing_long_press(&held)));

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    let view = window.targets_at(50.0, 50.0)[0].id();

    window.tree.remove(view);
    window.changed();

    assert_eq!(*held.borrow(), [true, false]);
}

#[test]
fn the_gestures_of_a_press_a_handler_panicked_in_start_over() {
    begin_app_errors();

    for simultaneous in [false, true] {
        let held = Rc::new(RefCell::new(Vec::new()));
        let mut window = Window::new(
            square()
                .recognize_with(
                    pressing_long_press(&held),
                    GestureOptions {
                        priority: GesturePriority::Normal,
                        simultaneous,
                    },
                )
                .on_pointer(|event| match event.kind {
                    PointerKind::Move => panic!("a move went wrong"),
                    kind => kind == PointerKind::Down,
                }),
        );

        window.move_to(50.0, 50.0);
        window.down(50.0, 50.0);

        assert_eq!(*held.borrow(), [true]);

        window.move_to(51.0, 50.0);

        assert_eq!(
            *held.borrow(),
            [true, false],
            "simultaneous: {simultaneous}"
        );
    }

    end_app_errors();
}

#[test]
fn a_pinch_that_is_cancelled_calls_its_cancel_and_one_with_no_callbacks_still_takes_the_event() {
    let cancelled = Rc::new(Cell::new(0));
    let mut window = Window::new(square().recognize(MagnifyGesture::new().on_cancelled({
        let cancelled = cancelled.clone();

        move || cancelled.set(cancelled.get() + 1)
    })));

    for phase in [GesturePhase::Began, GesturePhase::Cancelled] {
        window.events.magnify(MagnifyEvent {
            location: Point::new(50.0, 50.0),
            scale: 1.0,
            delta: 1.0,
            phase,
        });
    }

    assert_eq!(cancelled.get(), 1);

    let mut window = Window::new(square().recognize(MagnifyGesture::new()));

    window.events.magnify(MagnifyEvent {
        location: Point::new(50.0, 50.0),
        scale: 1.0,
        delta: 1.0,
        phase: GesturePhase::Began,
    });

    assert!(window.events.consumed());
}

#[test]
fn a_twist_and_a_two_finger_tap_are_given_to_the_handlers_made_for_them() {
    let degrees = Rc::new(RefCell::new(Vec::new()));
    let taps = Rc::new(RefCell::new(Vec::new()));
    let scales = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(
        square()
            .on_magnify({
                let scales = scales.clone();

                move |event| scales.borrow_mut().push(event.scale)
            })
            .on_rotate({
                let degrees = degrees.clone();

                move |event| degrees.borrow_mut().push(event.degrees)
            })
            .on_two_finger_double_tap({
                let taps = taps.clone();

                move |at| taps.borrow_mut().push(at)
            }),
    );

    for (delta, phase) in [(10.0, GesturePhase::Began), (5.0, GesturePhase::Changed)] {
        window.events.rotate(elg_ui::RotateEvent {
            location: Point::new(50.0, 50.0),
            degrees: 0.0,
            delta,
            phase,
        });
    }

    for (delta, phase) in [(2.0, GesturePhase::Began), (1.5, GesturePhase::Changed)] {
        window.events.magnify(MagnifyEvent {
            location: Point::new(50.0, 50.0),
            scale: 1.0,
            delta,
            phase,
        });
    }

    window.events.two_finger_double_tap(Point::new(40.0, 45.0));

    assert!(window.events.consumed());
    // The beginning reaches no callback of an `on_rotate`, which follows the changes.
    assert_eq!(*degrees.borrow(), [15.0]);
    assert_eq!(*scales.borrow(), [3.0]);
    assert_eq!(*taps.borrow(), [Point::new(40.0, 45.0)]);
}

#[test]
fn a_two_finger_tap_with_no_view_that_hears_it_is_not_taken() {
    let mut window = Window::new(square());

    window.events.two_finger_double_tap(Point::new(50.0, 50.0));

    assert!(!window.events.consumed());
}

#[test]
fn a_gesture_that_went_along_with_a_press_a_handler_panicked_in_is_cancelled_and_works_again() {
    begin_app_errors();

    let clock = Clock::start();
    let fired = Rc::new(Cell::new(0));
    let held = Rc::new(RefCell::new(Vec::new()));
    let panics = Rc::new(Cell::new(true));
    let mut window = Window::new(
        square()
            .recognize_with(
                LongPressGesture::with_options(
                    {
                        let fired = fired.clone();

                        move || fired.set(fired.get() + 1)
                    },
                    LongPressOptions {
                        duration: 0.1,
                        pressing: Some(Rc::new({
                            let held = held.clone();

                            move |now| held.borrow_mut().push(now)
                        })),
                        ..LongPressOptions::default()
                    },
                ),
                GestureOptions {
                    priority: GesturePriority::Normal,
                    simultaneous: true,
                },
            )
            .on_pointer({
                let panics = panics.clone();

                move |event| {
                    if event.kind == PointerKind::Move && panics.replace(false) {
                        panic!("a move went wrong");
                    }

                    event.kind == PointerKind::Down
                }
            }),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    clock.advance(0.2);
    window.events.tick();

    assert_eq!(fired.get(), 1);

    window.move_to(51.0, 50.0);

    // It had fired, so it hears the press end, and is not stuck as one that has fired.
    assert_eq!(held.borrow().last(), Some(&false));

    window.up(51.0, 50.0);
    window.down(50.0, 50.0);
    clock.advance(0.2);
    window.events.tick();

    assert_eq!(fired.get(), 2);

    end_app_errors();
}

#[test]
fn a_drag_that_went_along_with_a_press_a_handler_panicked_in_hears_it_cancelled() {
    begin_app_errors();

    let log: Log = Rc::default();
    let last = Rc::default();
    let mut window = Window::new(
        square()
            .recognize_with(
                recording_drag(options(4.0), &log, &last),
                GestureOptions {
                    priority: GesturePriority::Normal,
                    simultaneous: true,
                },
            )
            .on_pointer(|event| match event.kind {
                PointerKind::Move if event.window_location.x > 60.0 => panic!("went wrong"),
                kind => kind == PointerKind::Down,
            }),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.move_to(55.0, 50.0);

    assert_eq!(*log.borrow(), ["began", "changed"]);

    window.move_to(70.0, 50.0);

    assert_eq!(log.borrow().last().map(String::as_str), Some("cancelled"));

    end_app_errors();
}
