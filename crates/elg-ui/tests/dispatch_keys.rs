//! How keys, text, scrolling, pinches and twists reach handlers, and how Tab moves focus: the cases
//! of the C++ tab order, capture phase, raw input, consumed, disabled and leaving tests that do not
//! need controls, plus what the C++ dispatcher does that they do not pin down.

mod common;

use common::{Clock, Stops, Window, small_square, square};
use elg_animation::set_frame_time;
use elg_core::{begin_app_errors, end_app_errors};
use elg_geometry::Point;
use elg_platform::{GesturePhase, Key, Modifiers, PointerButton};
use elg_reactive::State;
use elg_ui::{
    Button, EventExt, EventHandler, EventResult, HStack, IntoView, KeyEvent, KeyKind, LayoutExt,
    MagnifyEvent, PointerKind, PressEvent, PressSource, RotateEvent, ScrollEvent, StyleExt,
    TextInputEvent, VStack, View,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

fn push(log: &Log, text: impl Into<String>) {
    log.borrow_mut().push(text.into());
}

fn text(window: &mut Window, text: &str) {
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
}

fn tabs() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

#[test]
fn a_key_is_consumed_only_when_a_handler_takes_it() {
    let mut window = Window::new(
        square()
            .focusable(true)
            .on_key(|event| event.key == Key::Letter('A')),
    );

    window.click(50.0, 50.0);

    window.key(KeyKind::Down, Key::Letter('A'));

    assert!(window.events.consumed());

    window.key(KeyKind::Down, Key::Letter('B'));

    assert!(!window.events.consumed());
}

#[test]
fn moving_focus_with_tab_counts_as_handling_the_key() {
    let mut window = Window::new(square().focusable(true));

    window.key(KeyKind::Down, Key::Tab);

    assert!(window.events.consumed());
    assert!(window.focus.focused().is_some());

    window.key(KeyKind::Down, Key::Letter('B'));

    assert!(!window.events.consumed());
}

#[test]
fn tab_with_no_stop_is_not_handled() {
    let mut window = Window::new(square());

    window.key(KeyKind::Down, Key::Tab);

    assert!(!window.events.consumed());
}

#[test]
fn keys_and_text_reach_capture_handlers_around_the_focused_view_first() {
    let log: Log = Rc::default();
    let mut window = Window::fill(
        square()
            .on_text_input({
                let log = log.clone();

                move |_| {
                    push(&log, "field text");

                    true
                }
            })
            .on_key_press(Key::Letter('A'), {
                let log = log.clone();

                move || push(&log, "field key")
            })
            .padding(10.0)
            .on_text_input_capture({
                let log = log.clone();

                move |_| {
                    push(&log, "outer text");

                    false
                }
            })
            .on_key_press_capture(Key::Letter('A'), {
                let log = log.clone();

                move || push(&log, "outer key")
            })
            .frame(100.0, 100.0),
    );

    // Focus the field.
    window.key(KeyKind::Down, Key::Tab);

    assert!(window.focus.focused().is_some());

    window.key(KeyKind::Down, Key::Letter('A'));
    text(&mut window, "a");

    assert_eq!(*log.borrow(), ["outer key", "outer text", "field text"]);
}

#[test]
fn scrolling_reaches_capture_handlers_first() {
    let log: Log = Rc::default();
    let mut window = Window::fill(
        square()
            .on_scroll({
                let log = log.clone();

                move |_| {
                    push(&log, "inner");

                    true
                }
            })
            .padding(10.0)
            .on_scroll_capture({
                let log = log.clone();

                move |_| {
                    push(&log, "outer");

                    false
                }
            })
            .frame(100.0, 100.0),
    );

    window
        .events
        .scroll(ScrollEvent::new(Point::new(50.0, 50.0), 0.0, 10.0));

    assert_eq!(*log.borrow(), ["outer", "inner"]);
}

fn two_columns(log: &Log) -> Window {
    let column = |name: &'static str, log: &Log| {
        let log = log.clone();

        square().frame(50.0, 100.0).on_scroll(move |_| {
            push(&log, name);

            true
        })
    };

    Window::fill(
        HStack::new()
            .spacing(0.0)
            .child(column("left", log))
            .child(column("right", log)),
    )
}

fn scroll_at(window: &mut Window, x: f32, phase: GesturePhase) {
    let mut event = ScrollEvent::new(Point::new(x, 50.0), 0.0, 10.0);

    event.phase = phase;
    window.events.scroll(event);
}

#[test]
fn a_scroll_gesture_stays_with_the_view_that_took_its_first_event() {
    let log: Log = Rc::default();
    let mut window = two_columns(&log);

    scroll_at(&mut window, 25.0, GesturePhase::Began);
    // The fingers moved over the other view.
    scroll_at(&mut window, 75.0, GesturePhase::Changed);

    assert_eq!(*log.borrow(), ["left", "left"]);
}

#[test]
fn a_wheel_goes_to_the_view_that_took_the_last_notch_until_it_pauses_or_the_pointer_moves() {
    let clock = Clock::start();
    let log: Log = Rc::default();
    let mut window = two_columns(&log);

    scroll_at(&mut window, 25.0, GesturePhase::None);
    clock.advance(0.3);
    scroll_at(&mut window, 75.0, GesturePhase::None);

    assert_eq!(*log.borrow(), ["left", "left"]);

    // A pause of more than half a second starts a new gesture.
    clock.advance(0.6);
    scroll_at(&mut window, 75.0, GesturePhase::None);

    assert_eq!(log.borrow().last().map(String::as_str), Some("right"));

    // The pointer moving a little, or at once, keeps it.
    clock.advance(0.2);
    window.move_to(72.0, 50.0);
    scroll_at(&mut window, 25.0, GesturePhase::None);

    assert_eq!(log.borrow().last().map(String::as_str), Some("right"));

    clock.advance(0.05);
    window.move_to(75.0, 50.0);
    scroll_at(&mut window, 25.0, GesturePhase::None);

    assert_eq!(log.borrow().last().map(String::as_str), Some("right"));

    // Moving far, after the wheel has been still for a moment, ends it.
    clock.advance(0.2);
    window.move_to(25.0, 50.0);
    window.move_to(75.0, 50.0);
    window.move_to(25.0, 50.0);
    scroll_at(&mut window, 25.0, GesturePhase::None);

    assert_eq!(log.borrow().last().map(String::as_str), Some("left"));
}

#[test]
fn a_phased_scroll_stays_until_the_next_one_begins_and_momentum_does_not_begin_one() {
    let clock = Clock::start();
    let log: Log = Rc::default();
    let mut window = two_columns(&log);

    scroll_at(&mut window, 25.0, GesturePhase::Began);

    // Neither time nor the pointer moving end it.
    clock.advance(5.0);
    window.move_to(75.0, 50.0);
    scroll_at(&mut window, 75.0, GesturePhase::Changed);

    assert_eq!(log.borrow().last().map(String::as_str), Some("left"));

    // The coasting after the fingers lifted is the same gesture.
    let mut momentum = ScrollEvent::new(Point::new(75.0, 50.0), 0.0, 5.0);

    momentum.phase = GesturePhase::Began;
    momentum.momentum = true;
    window.events.scroll(momentum);

    assert_eq!(log.borrow().last().map(String::as_str), Some("left"));

    scroll_at(&mut window, 75.0, GesturePhase::Began);

    assert_eq!(log.borrow().last().map(String::as_str), Some("right"));

    // A wheel after a touch pad gesture is a gesture of its own.
    scroll_at(&mut window, 25.0, GesturePhase::None);

    assert_eq!(log.borrow().last().map(String::as_str), Some("left"));
}

#[test]
fn on_scroll_gets_view_local_scrolls_and_unconsumed_ones_go_on_outwards() {
    for take in [false, true] {
        let inner = Rc::new(RefCell::new(None));
        let outer = Rc::new(Cell::new(0));
        let mut window = Window::new(
            square()
                .on_scroll({
                    let inner = inner.clone();

                    move |event| {
                        *inner.borrow_mut() = Some(*event);

                        take
                    }
                })
                .padding(0.0)
                .on_scroll({
                    let outer = outer.clone();

                    move |_| {
                        outer.set(outer.get() + 1);

                        true
                    }
                }),
        );

        window
            .events
            .scroll(ScrollEvent::new(Point::new(30.0, 40.0), 0.0, 3.0));

        let event = inner.borrow().expect("the inner handler heard it");

        assert_eq!(event.location, Point::new(5.0, 15.0));
        assert_eq!(event.window_location.y, 40.0);
        assert_eq!(event.dy, 3.0);
        assert_eq!(outer.get(), if take { 0 } else { 1 });
    }
}

#[test]
fn on_key_sees_downs_and_ups_and_on_key_press_only_downs_of_its_key() {
    let kinds = Rc::new(RefCell::new(Vec::new()));
    let presses = Rc::new(Cell::new(0));
    let mut window = Window::new(
        square()
            .focusable(true)
            .on_key_press(Key::Letter('A'), {
                let presses = presses.clone();

                move || presses.set(presses.get() + 1)
            })
            .on_key({
                let kinds = kinds.clone();

                move |event| {
                    kinds.borrow_mut().push(event.kind);

                    false
                }
            }),
    );

    // The press focuses it.
    window.click(50.0, 50.0);

    for key in [Key::Letter('B'), Key::Letter('A')] {
        window.key(KeyKind::Down, key);
        window.key(KeyKind::Up, key);
    }

    assert_eq!(*kinds.borrow(), [KeyKind::Down, KeyKind::Up, KeyKind::Up]);
    assert_eq!(presses.get(), 1);
}

#[test]
fn on_text_input_makes_the_view_focusable_and_gets_what_is_typed() {
    let typed = Rc::new(RefCell::new(String::new()));
    let compositions = Rc::new(Cell::new(0));
    let mut window = Window::new(square().on_text_input({
        let (typed, compositions) = (typed.clone(), compositions.clone());

        move |event| {
            match event {
                TextInputEvent::Commit(text) => typed.borrow_mut().push_str(text),
                TextInputEvent::Composition { .. } => compositions.set(compositions.get() + 1),
            }

            true
        }
    }));

    // Nothing has focus yet.
    text(&mut window, "lost");

    assert!(!window.events.consumed());

    window.click(50.0, 50.0);

    assert!(window.focus.accepts_text_input());

    text(&mut window, "hé");
    window.events.text_input(&TextInputEvent::Composition {
        text: "k".to_owned(),
        cursor: 1,
    });

    assert_eq!(*typed.borrow(), "hé");
    assert_eq!(compositions.get(), 1);
}

#[test]
fn with_nothing_focused_a_key_goes_to_the_root_alone() {
    let log: Log = Rc::default();
    let handler = |name: &'static str, log: &Log| {
        let log = log.clone();

        move |_: &KeyEvent| {
            push(&log, name);

            false
        }
    };
    let mut window = Window::fill(
        square()
            .on_key(handler("inside", &log))
            .frame(100.0, 100.0)
            .on_key(handler("root", &log)),
    );

    window.key(KeyKind::Down, Key::Letter('A'));

    assert_eq!(*log.borrow(), ["root"]);
}

fn tab_row(stops: &Stops, empty: &State<bool>, field: &State<bool>) -> Window {
    Window::sized(
        HStack::new()
            .child(stops.stop("a"))
            .child(small_square().focused(empty.binding()))
            .child(stops.stop("b").focused(field.binding()))
            .child(stops.stop("c")),
        400.0,
        400.0,
    )
}

#[test]
fn tab_goes_through_the_stops_in_tree_order_scopes_included_and_wraps() {
    let stops = Stops::new();
    let empty = State::new(false);
    let field = State::new(false);
    let mut window = tab_row(&stops, &empty, &field);

    window.press(Key::Tab);

    assert_eq!(stops.log(), ["+a"]);

    window.press(Key::Tab);

    assert!(empty.get(), "a scope with nothing inside is a stop itself");

    window.press(Key::Tab);

    // The field, and not the scope around it.
    assert_eq!(stops.log(), ["+a", "-a", "+b"]);
    assert!(field.get());

    window.press(Key::Tab);
    window.press(Key::Tab);

    // Wrapped around.
    assert_eq!(stops.log().last().map(String::as_str), Some("+a"));

    // And back.
    window.press_with(Key::Tab, tabs());

    assert_eq!(stops.log().last().map(String::as_str), Some("+c"));
    assert!(window.focus.ring_visible());
    assert!(window.focus.navigated());
}

#[test]
fn shift_tab_with_nothing_focused_goes_to_the_last_stop() {
    let stops = Stops::new();
    let mut window = Window::fill(HStack::new().child(stops.stop("a")).child(stops.stop("b")));

    window.press_with(Key::Tab, tabs());

    assert_eq!(stops.log(), ["+b"]);
}

#[test]
fn one_tab_asks_each_stop_once_however_deep_the_focus_scopes_nest() {
    let stops = Stops::new();
    let flags: Vec<State<bool>> = (0..24).map(|_| State::new(false)).collect();
    let mut view = stops.stop("inner");

    for flag in &flags {
        view = view.focused(flag.binding());
    }

    let mut window = Window::fill(view);

    stops.asked.set(0);
    window.press(Key::Tab);

    assert_eq!(stops.log(), ["+inner"]);
    assert!(stops.asked.get() <= 2, "asked {} times", stops.asked.get());
}

#[test]
fn tab_does_not_move_focus_with_control_alt_or_super_held_or_when_a_handler_took_it() {
    let stops = Stops::new();
    let taken = Rc::new(Cell::new(false));
    let mut window = Window::fill(
        HStack::new()
            .child(stops.stop("a"))
            .child(stops.stop("b"))
            .on_key({
                let taken = taken.clone();

                move |event| taken.get() && event.key == Key::Tab
            }),
    );

    for modifiers in [
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        Modifiers {
            super_key: true,
            ..Modifiers::default()
        },
    ] {
        window.press_with(Key::Tab, modifiers);
    }

    assert!(stops.log().is_empty());

    // Only the press of the key moves it, and not the release.
    window.key(KeyKind::Up, Key::Tab);

    assert!(stops.log().is_empty());

    taken.set(true);
    window.press(Key::Tab);

    assert!(stops.log().is_empty());

    taken.set(false);
    window.press(Key::Tab);

    assert_eq!(stops.log(), ["+a"]);
}

#[test]
fn a_handler_that_panics_on_tab_keeps_focus_from_moving() {
    begin_app_errors();

    let stops = Stops::new();
    let mut window = Window::fill(
        HStack::new()
            .child(stops.stop("a"))
            .on_key(|_| panic!("a key went wrong")),
    );

    window.key(KeyKind::Down, Key::Tab);

    assert!(window.events.consumed());
    assert!(stops.log().is_empty());

    end_app_errors();
}

#[test]
fn menus_move_focus_with_the_arrows_and_the_ends_with_home_and_end() {
    let stops = Stops::new();
    let mut window = Window::fill(
        VStack::new()
            .child(stops.stop("a"))
            .child(stops.stop("b"))
            .child(stops.stop("c")),
    );

    window.press(Key::Down);

    assert!(stops.log().is_empty(), "only for menus");

    window.events.set_menu_navigation(true);
    window.press(Key::Down);
    window.press(Key::Down);
    window.press(Key::Up);
    window.press(Key::End);
    window.press(Key::Home);

    assert_eq!(
        stops
            .log()
            .iter()
            .filter(|entry| entry.starts_with('+'))
            .cloned()
            .collect::<Vec<_>>(),
        ["+a", "+b", "+a", "+c", "+a"]
    );
}

#[test]
fn a_disabled_view_takes_no_keys_or_focus_and_focus_leaves_it() {
    let off = State::new(false);
    let keys = Rc::new(Cell::new(0));
    let mut window = Window::new(
        square()
            .focusable(true)
            .on_key_press(Key::Space, {
                let keys = keys.clone();

                move || keys.set(keys.get() + 1)
            })
            .disabled(move || off.get()),
    );

    window.press(Key::Tab);

    assert!(window.focus.focused().is_some());

    window.press(Key::Space);

    assert_eq!(keys.get(), 1);

    off.set(true);
    window.frame();

    assert_eq!(window.focus.focused(), None);

    window.press(Key::Tab);

    assert_eq!(window.focus.focused(), None);

    window.click(50.0, 50.0);

    assert_eq!(window.focus.focused(), None);
}

#[test]
fn a_view_that_activates_is_focused_by_a_click_and_activated_by_space_and_enter() {
    let activated = Rc::new(Cell::new(0));
    let mut window = Window::new(square().on_press({
        let activated = activated.clone();

        move |_| activated.set(activated.get() + 1)
    }));

    window.click(50.0, 50.0);

    assert_eq!(activated.get(), 1);

    window.press(Key::Space);

    assert_eq!(activated.get(), 2);

    window.press(Key::Enter);

    assert_eq!(activated.get(), 3);

    // Held keys do not repeat it.
    let mut repeat = KeyEvent::new(KeyKind::Down, Key::Space);

    repeat.repeat = true;
    window.events.key(repeat);

    assert_eq!(activated.get(), 3);
}

#[test]
fn a_press_says_what_it_was_made_with_and_how_many_came_right_after_each_other() {
    type Heard = Rc<RefCell<Vec<PressEvent>>>;

    let views: [fn(Heard) -> View; 2] = [
        |heard| {
            Button::default()
                .label(square())
                .on_press(move |press| heard.borrow_mut().push(*press))
        },
        |heard| square().on_press(move |press| heard.borrow_mut().push(*press)),
    ];

    for view in views {
        let heard = Heard::default();
        let mut window = Window::new(view(heard.clone()));
        let mut said = |act: &dyn Fn(&mut Window)| {
            act(&mut window);

            let press = heard.borrow_mut().pop().expect("it was pressed");

            assert!(heard.borrow().is_empty());

            (press.source, press.count, press.modifiers.shift)
        };

        set_frame_time(10.0);
        assert_eq!(
            said(&|window| window.click(50.0, 50.0)),
            (PressSource::Pointer, 1, false)
        );
        assert_eq!(
            said(&|window| {
                let shift = Modifiers {
                    shift: true,
                    ..Modifiers::default()
                };

                for kind in [PointerKind::Down, PointerKind::Up] {
                    window
                        .0
                        .pointer_button(kind, 50.0, 50.0, PointerButton::Left, 2, shift);
                }
            }),
            (PressSource::Pointer, 2, true)
        );

        // The keys are not counted with the clicks, nor one key with another.
        for (key, time, count) in [
            (Key::Enter, 10.0, 1),
            (Key::Enter, 10.3, 2),
            (Key::Enter, 10.6, 3),
            (Key::Space, 10.7, 1),
            (Key::Space, 10.9, 2),
            (Key::Space, 12.0, 1),
        ] {
            set_frame_time(time);
            assert_eq!(
                said(&|window| window.press(key)),
                (PressSource::Key, count, false),
                "{key:?} at {time}"
            );
        }
    }

    set_frame_time(0.0);
}

/// How often a button was pressed and `on_press` on what `around` makes of it was called, for a click and an Enter, and
/// how many stops Tab has.
fn pressed_with(around: impl Fn(View) -> View) -> (i32, i32, usize) {
    let (own, heard) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (owns, hears) = (own.clone(), heard.clone());
    let button = Button::new(square(), move || owns.set(owns.get() + 1)).into_view();
    let mut window = Window::fill(around(button).on_press(move |_| hears.set(hears.get() + 1)));

    window.click(50.0, 50.0);
    window.press(Key::Enter);

    let stops = window.focus.order(window.root).len();

    (own.get(), heard.get(), stops)
}

#[test]
fn a_press_of_a_control_is_heard_by_what_is_on_it_and_not_by_what_it_is_in() {
    assert_eq!(pressed_with(|button| button), (2, 2, 1));
    assert_eq!(
        pressed_with(|button| button
            .padding(4.0)
            .overlay(square().allows_hit_testing(false))),
        (2, 2, 1)
    );

    // A stack is not the button, also when that is all there is in it.
    assert_eq!(
        pressed_with(|button| VStack::new().child(button).into_view()),
        (2, 0, 2)
    );
}

#[test]
fn a_view_that_is_not_enabled_is_not_activated_by_a_click_or_a_key() {
    let activated = Rc::new(Cell::new(0));
    let mut window = Window::new(
        square()
            .on_press({
                let activated = activated.clone();

                move |_| activated.set(activated.get() + 1)
            })
            .disabled(true),
    );

    window.click(50.0, 50.0);
    window.press(Key::Space);

    assert_eq!(activated.get(), 0);
}

#[test]
fn a_focused_view_that_goes_takes_focus_with_it() {
    let mut window = Window::new(square().focusable(true));

    window.press(Key::Tab);

    let focused = window.focus.focused().expect("focus");

    window.tree.remove(focused);
    window.changed();

    assert_eq!(window.focus.focused(), None);
}

/// A handler of pinches and twists that takes what it is told to, and says what it heard.
struct TwoFingers {
    name: &'static str,
    log: Log,
    takes: bool,
}

impl EventHandler for TwoFingers {
    fn magnify(&mut self, event: &MagnifyEvent) -> EventResult {
        push(
            &self.log,
            format!("{} magnify {:?} {}", self.name, event.phase, event.scale),
        );

        EventResult::consumed_if(self.takes)
    }

    fn rotate(&mut self, event: &RotateEvent) -> EventResult {
        push(
            &self.log,
            format!("{} rotate {:?} {}", self.name, event.phase, event.degrees),
        );

        EventResult::consumed_if(self.takes)
    }

    fn two_finger_double_tap(&mut self, _: Point) -> EventResult {
        push(&self.log, format!("{} tap", self.name));

        EventResult::consumed_if(self.takes)
    }
}

fn pinch(location: (f32, f32), delta: f32, phase: GesturePhase) -> MagnifyEvent {
    MagnifyEvent {
        location: Point::new(location.0, location.1),
        scale: 1.0,
        delta,
        phase,
    }
}

fn nested(log: &Log, inner_takes: bool, outer_takes: bool) -> Window {
    let (inner, outer) = (log.clone(), log.clone());

    Window::new(
        square()
            .with_handler(move || TwoFingers {
                name: "inner",
                log: inner.clone(),
                takes: inner_takes,
            })
            .padding(0.0)
            .with_handler(move || TwoFingers {
                name: "outer",
                log: outer.clone(),
                takes: outer_takes,
            }),
    )
}

#[test]
fn a_pinch_goes_to_the_innermost_view_that_takes_it_and_stays_with_it_with_its_scale_added_up() {
    let log: Log = Rc::default();
    let mut window = nested(&log, false, true);
    let at = (50.0, 50.0);

    window.events.magnify(pinch(at, 2.0, GesturePhase::Began));
    window
        .events
        .magnify(pinch((5.0, 5.0), 1.5, GesturePhase::Changed));
    window.events.magnify(pinch(at, 1.0, GesturePhase::Ended));
    // Not latched any more: it goes to the views under the pointer again.
    window.events.magnify(pinch(at, 1.0, GesturePhase::Changed));
    // A new gesture starts from its own first delta.
    window.events.magnify(pinch(at, 1.5, GesturePhase::Began));

    assert_eq!(
        *log.borrow(),
        [
            "inner magnify Began 2",
            "outer magnify Began 2",
            "outer magnify Changed 3",
            "outer magnify Ended 3",
            "inner magnify Began 1.5",
            "outer magnify Began 1.5",
        ]
    );
}

#[test]
fn a_twist_adds_up_its_degrees_and_a_began_starts_again() {
    let log: Log = Rc::default();
    let mut window = nested(&log, true, true);
    let twist = |delta: f32, phase| RotateEvent {
        location: Point::new(50.0, 50.0),
        degrees: 0.0,
        delta,
        phase,
    };

    window.events.rotate(twist(10.0, GesturePhase::Began));
    window.events.rotate(twist(5.0, GesturePhase::Changed));
    window.events.rotate(twist(5.0, GesturePhase::Ended));
    window.events.rotate(twist(7.0, GesturePhase::Began));

    assert_eq!(
        *log.borrow(),
        [
            "inner rotate Began 10",
            "inner rotate Changed 15",
            "inner rotate Ended 20",
            "inner rotate Began 7",
        ]
    );
}

#[test]
fn a_pinch_that_nothing_takes_is_not_consumed_and_a_two_finger_tap_goes_inside_out() {
    let log: Log = Rc::default();
    let mut window = nested(&log, false, false);

    window
        .events
        .magnify(pinch((50.0, 50.0), 2.0, GesturePhase::Began));

    assert!(!window.events.consumed());

    window.events.two_finger_double_tap(Point::new(50.0, 50.0));

    assert!(!window.events.consumed());

    let log: Log = Rc::default();
    let mut window = nested(&log, true, true);

    window.events.two_finger_double_tap(Point::new(50.0, 50.0));

    assert!(window.events.consumed());
    assert_eq!(*log.borrow(), ["inner tap"]);
}

#[test]
fn a_pinch_that_is_latched_to_a_view_that_goes_or_is_disabled_is_cancelled() {
    let log: Log = Rc::default();
    let mut window = nested(&log, true, true);

    window
        .events
        .magnify(pinch((50.0, 50.0), 2.0, GesturePhase::Began));

    let inner = window.targets_at(50.0, 50.0).pop().expect("the inner view");

    window.tree.remove(inner.id());
    window.changed();

    assert_eq!(
        *log.borrow(),
        ["inner magnify Began 2", "inner magnify Cancelled 2"]
    );

    let off = State::new(false);
    let log: Log = Rc::default();
    let handler_log = log.clone();
    let mut window = Window::new(
        square()
            .with_handler(move || TwoFingers {
                name: "view",
                log: handler_log.clone(),
                takes: true,
            })
            .disabled(move || off.get()),
    );

    window
        .events
        .magnify(pinch((50.0, 50.0), 2.0, GesturePhase::Began));
    off.set(true);
    window.frame();

    assert_eq!(
        *log.borrow(),
        ["view magnify Began 2", "view magnify Cancelled 2"]
    );

    // Nothing is told after it, and a disabled view takes no pinch of its own.
    window
        .events
        .magnify(pinch((50.0, 50.0), 1.5, GesturePhase::Changed));
    window
        .events
        .magnify(pinch((50.0, 50.0), 1.5, GesturePhase::Began));

    assert_eq!(log.borrow().len(), 2);
    assert!(!window.events.consumed());
}

#[test]
fn a_wheel_latched_to_a_view_that_goes_is_let_go() {
    let clock = Clock::start();
    let log: Log = Rc::default();
    let mut window = two_columns(&log);

    scroll_at(&mut window, 25.0, GesturePhase::None);

    let left = window.targets_at(25.0, 50.0)[0].id();

    window.tree.remove(left);
    window.changed();
    clock.advance(0.1);
    scroll_at(&mut window, 75.0, GesturePhase::None);

    assert_eq!(*log.borrow(), ["left", "right"]);
}

#[test]
fn text_and_keys_are_given_to_nothing_after_a_press_moved_focus_off_a_view() {
    let log: Log = Rc::default();
    let mut window = Window::fill(
        HStack::new()
            .spacing(0.0)
            .child(small_square().on_text_input({
                let log = log.clone();

                move |_| {
                    push(&log, "field");

                    true
                }
            }))
            .child(small_square()),
    );

    window.click(10.0, 10.0);
    text(&mut window, "a");
    // A press on what takes no focus clears it.
    window.click(30.0, 10.0);
    text(&mut window, "b");

    assert_eq!(*log.borrow(), ["field"]);
}

#[test]
fn a_scroll_handler_inside_an_offset_is_given_the_pointer_where_it_was_laid_out() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::fill(
        square()
            .on_scroll({
                let seen = seen.clone();

                move |event| {
                    seen.borrow_mut().push(event.location);

                    true
                }
            })
            .frame(20.0, 20.0)
            .offset(30.0, 10.0),
    );

    window
        .events
        .scroll(ScrollEvent::new(Point::new(45.0, 15.0), 0.0, 3.0));

    assert_eq!(*seen.borrow(), [Point::new(15.0, 5.0)]);
}

#[test]
fn capture_handlers_hear_keys_from_the_outermost_in() {
    let log: Log = Rc::default();
    let capture = |name: &'static str, log: &Log| {
        let log = log.clone();

        move |_: &KeyEvent| {
            push(&log, name);

            false
        }
    };
    let mut window = Window::fill(
        small_square()
            .focusable(true)
            .on_key_capture(capture("inner", &log))
            .on_key_capture(capture("outer", &log)),
    );

    window.press(Key::Tab);
    log.borrow_mut().clear();
    window.key(KeyKind::Down, Key::Letter('A'));

    assert_eq!(*log.borrow(), ["outer", "inner"]);
}

#[test]
fn text_is_dropped_when_nothing_has_focus_even_for_a_handler_at_the_root() {
    let heard = Rc::new(Cell::new(0));
    let mut window = Window::fill(small_square().on_text_input_capture({
        let heard = heard.clone();

        move |_| {
            heard.set(heard.get() + 1);

            true
        }
    }));

    text(&mut window, "a");

    assert_eq!(heard.get(), 0);
    assert!(!window.events.consumed());
}
