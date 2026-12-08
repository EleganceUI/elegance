//! Views with handlers of events: where they are hit, what a disabled view still hears, and what
//! the handlers do with the events they are given.

mod common;

use common::{Window, square};
use elg_geometry::{Point, Rect};
use elg_platform::{GesturePhase, Key, Modifiers, PointerButton};
use elg_reactive::State;
use elg_ui::{
    ClickOptions, EffectsExt, EnvironmentExt, EventExt, EventPhase, EventResult, EventTarget,
    FocusRole, HoverDelay, HoverDelayKey, IntoView, KeyEvent, KeyKind, PointerEvent, PointerKind,
    PointerStyle, ScrollEvent, Spacer, TextInputEvent, ViewExt,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const FRAME: Rect = Rect {
    x: 25.0,
    y: 25.0,
    width: 50.0,
    height: 50.0,
};

fn only_target(window: &Window, x: f32, y: f32) -> EventTarget {
    let mut targets = window.targets_at(x, y);

    assert_eq!(targets.len(), 1, "one handler under ({x}, {y})");

    targets.remove(0)
}

fn pointer(kind: PointerKind, x: f32, y: f32) -> PointerEvent {
    PointerEvent::new(kind, Point::new(x, y))
}

#[test]
fn a_view_with_a_handler_is_on_the_path_where_its_content_is_hit() {
    let window = Window::new(square().on_pointer(|_| false));

    assert_eq!(window.targets_at(50.0, 50.0).len(), 1);
    assert!(window.targets_at(90.0, 90.0).is_empty());
}

#[test]
fn the_outer_handler_comes_first_on_the_path() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let inner = log.clone();
    let outer = log.clone();
    let window = Window::new(
        square()
            .on_pointer_capture(move |_| {
                inner.borrow_mut().push("inner");
                false
            })
            .on_pointer(move |_| {
                outer.borrow_mut().push("outer");
                false
            }),
    );
    let targets = window.targets_at(50.0, 50.0);

    assert_eq!(targets.len(), 2);

    // The outer one was made last, and is first on the path.
    targets[0].pointer(&pointer(PointerKind::Down, 50.0, 50.0), FRAME);
    targets[1].pointer(&pointer(PointerKind::Down, 50.0, 50.0), FRAME);

    assert_eq!(*log.borrow(), ["outer", "inner"]);
    assert_eq!(targets[0].phase(), EventPhase::Bubble);
    assert_eq!(targets[1].phase(), EventPhase::Capture);
}

#[test]
fn a_window_drag_area_is_hit_where_its_content_is_empty() {
    let window = Window::new(Spacer::new().window_drag_area(true));

    assert!(only_target(&window, 50.0, 50.0).drags_window());
    assert!(window.targets_at(10.0, 10.0).is_empty());
}

#[test]
fn a_window_drag_area_that_is_off_is_not_hit_in_the_gaps() {
    let window = Window::new(Spacer::new().window_drag_area(false));

    assert!(window.targets_at(50.0, 50.0).is_empty());
}

#[test]
fn a_view_is_disabled_by_the_environment_and_can_be_enabled_again() {
    let off = State::new(false);
    let flag = off.clone();
    let window = Window::new(square().on_pointer(|_| true).disabled(move || flag.get()));

    assert!(only_target(&window, 50.0, 50.0).enabled());

    off.set(true);
    elg_reactive::flush_effects();

    assert!(!only_target(&window, 50.0, 50.0).enabled());

    off.set(false);
    elg_reactive::flush_effects();

    assert!(only_target(&window, 50.0, 50.0).enabled());
}

#[test]
fn what_is_outside_disabled_is_not_disabled() {
    let window = Window::new(
        square()
            .on_pointer(|_| true)
            .disabled(true)
            .on_pointer(|_| true),
    );
    let targets = window.targets_at(50.0, 50.0);

    assert_eq!(targets.len(), 2);
    assert!(targets[0].enabled());
    assert!(!targets[1].enabled());
}

#[test]
fn a_window_drag_area_stays_enabled_when_disabled() {
    let window = Window::new(square().window_drag_area(true).disabled(true));

    assert!(only_target(&window, 50.0, 50.0).enabled());
}

#[test]
fn a_disabled_view_hears_hover_and_cancel_scrolling_and_the_loss_of_focus() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let window = Window::new(
        square()
            .on_pointer({
                let heard = heard.clone();

                move |event| {
                    heard.borrow_mut().push(format!("{:?}", event.kind));
                    true
                }
            })
            .on_scroll({
                let heard = heard.clone();

                move |_| {
                    heard.borrow_mut().push("scroll".to_owned());
                    true
                }
            })
            .disabled(true),
    );
    let targets = window.targets_at(50.0, 50.0);

    // The scroll handler was made last, so it is the outer one.
    assert_eq!(targets.len(), 2);

    for kind in [
        PointerKind::Down,
        PointerKind::Up,
        PointerKind::Move,
        PointerKind::Hover,
        PointerKind::Cancel,
    ] {
        let result = targets[1].pointer(&pointer(kind, 50.0, 50.0), FRAME);
        let passes = matches!(kind, PointerKind::Hover | PointerKind::Cancel);

        // The handler takes everything it hears, so what is consumed is what got to it.
        assert_eq!(result.consumed, passes, "{kind:?}");
    }

    let scroll = ScrollEvent::new(Point::new(50.0, 50.0), 0.0, 3.0);

    assert!(targets[0].scroll(&scroll, FRAME).consumed);

    assert_eq!(*heard.borrow(), ["Hover", "Cancel", "scroll"]);
}

#[test]
fn a_disabled_view_hears_no_keys_text_or_gestures_and_cannot_take_focus() {
    let keys = Rc::new(Cell::new(0));
    let texts = Rc::new(Cell::new(0));
    let window = Window::new(
        square()
            .on_key({
                let keys = keys.clone();

                move |_| {
                    keys.set(keys.get() + 1);
                    true
                }
            })
            .on_text_input({
                let texts = texts.clone();

                move |_| {
                    texts.set(texts.get() + 1);
                    true
                }
            })
            .disabled(true),
    );

    for target in window.targets_at(50.0, 50.0) {
        assert!(
            !target
                .key(&KeyEvent::new(KeyKind::Down, Key::Space))
                .consumed
        );
        assert!(
            !target
                .text_input(&TextInputEvent::Commit("a".into()))
                .consumed
        );
        assert!(!target.focusable());
        assert!(!target.accepts_text_input());
    }

    assert_eq!((keys.get(), texts.get()), (0, 0));
}

#[test]
fn a_pointer_handler_is_given_locations_in_its_view() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let window = Window::new(square().on_pointer({
        let seen = seen.clone();

        move |event| {
            seen.borrow_mut()
                .push((event.location, event.window_location));
            false
        }
    }));
    let target = only_target(&window, 30.0, 40.0);

    target.pointer(&pointer(PointerKind::Hover, 30.0, 40.0), FRAME);

    assert_eq!(
        *seen.borrow(),
        [(Point::new(5.0, 15.0), Point::new(30.0, 40.0))]
    );
}

#[test]
fn a_scroll_handler_is_given_locations_in_its_view() {
    let seen = Rc::new(RefCell::new(None));
    let window = Window::new(square().on_scroll({
        let seen = seen.clone();

        move |event| {
            *seen.borrow_mut() = Some(*event);
            true
        }
    }));
    let target = only_target(&window, 30.0, 40.0);
    let mut event = ScrollEvent::new(Point::new(30.0, 40.0), 0.0, 3.0);

    event.phase = GesturePhase::Changed;

    assert!(target.scroll(&event, FRAME).consumed);

    let event = seen.borrow().expect("a scroll");

    assert_eq!(event.location, Point::new(5.0, 15.0));
    assert_eq!(event.window_location, Point::new(30.0, 40.0));
    assert_eq!(event.dy, 3.0);
}

#[test]
fn a_key_press_takes_the_downs_of_its_key_only() {
    let presses = Rc::new(Cell::new(0));
    let window = Window::new(square().on_key_press(Key::Letter('A'), {
        let presses = presses.clone();

        move || presses.set(presses.get() + 1)
    }));
    let target = only_target(&window, 50.0, 50.0);
    let key = |kind, key| target.key(&KeyEvent::new(kind, key)).consumed;

    assert!(!key(KeyKind::Down, Key::Letter('B')));
    assert!(!key(KeyKind::Up, Key::Letter('A')));
    assert_eq!(presses.get(), 0);

    assert!(key(KeyKind::Down, Key::Letter('A')));
    assert_eq!(presses.get(), 1);
}

#[test]
fn text_input_makes_a_view_a_stop_and_its_capture_form_does_not() {
    let bubble = Window::new(square().on_text_input(|_| true));
    let capture = Window::new(square().on_text_input_capture(|_| true));
    let bubble = only_target(&bubble, 50.0, 50.0);
    let capture = only_target(&capture, 50.0, 50.0);

    assert!(bubble.focusable() && bubble.accepts_text_input());
    assert!(!capture.focusable() && !capture.accepts_text_input());
    assert_eq!(capture.phase(), EventPhase::Capture);
}

#[test]
fn focusable_says_whether_the_view_is_a_stop_and_false_blocks_what_is_inside() {
    let on = Window::new(square().focusable(true));
    let off = Window::new(square().focusable(false));
    let on = only_target(&on, 50.0, 50.0);
    let off = only_target(&off, 50.0, 50.0);

    assert!(on.focusable());
    assert_eq!(on.focus_role(), FocusRole::Plain);
    assert!(!off.focusable());
    assert_eq!(off.focus_role(), FocusRole::Blocks);
}

#[test]
fn a_handlers_hover_delay_is_the_environments_unless_it_has_its_own() {
    let slow = HoverDelay {
        enter: 0.5,
        exit: 0.25,
    };
    let window = Window::new(
        square()
            .on_hover_change(|_| {})
            .on_pointer_enter(|| {})
            .on_pointer_leave(|| {})
            .hover_delay(slow),
    );
    let targets = window.targets_at(50.0, 50.0);

    // The last one made is the first on the path.
    assert_eq!(targets.len(), 3);
    assert_eq!(targets[0].hover_delay(), HoverDelay::default());
    assert_eq!(targets[1].hover_delay(), HoverDelay::default());
    assert_eq!(targets[2].hover_delay(), slow);
}

#[test]
fn the_hover_delay_is_none_where_nothing_sets_it() {
    let window = Window::new(square().on_hover_change(|_| {}));

    assert_eq!(
        only_target(&window, 50.0, 50.0).hover_delay(),
        HoverDelay::default()
    );
}

#[test]
fn a_hover_delay_of_a_view_outside_is_not_seen_by_a_handler_that_is_outside_it() {
    let window = Window::new(
        square()
            .environment::<HoverDelayKey>(HoverDelay {
                enter: 1.0,
                exit: 1.0,
            })
            .on_hover_change(|_| {}),
    );

    assert_eq!(
        only_target(&window, 50.0, 50.0).hover_delay(),
        HoverDelay::default()
    );
}

#[test]
fn a_pointer_style_is_read_when_asked_and_a_disabled_view_has_none() {
    let style = State::new(PointerStyle::Pointer);
    let shown = style.clone();
    let on = Window::new(square().pointer_style(move || shown.get()));
    let target = only_target(&on, 50.0, 50.0);

    assert_eq!(
        target.pointer_style(Point::new(50.0, 50.0)),
        PointerStyle::Pointer
    );

    style.set(PointerStyle::Text);

    assert_eq!(
        target.pointer_style(Point::new(50.0, 50.0)),
        PointerStyle::Text
    );

    let off = Window::new(square().pointer_style(PointerStyle::Pointer).disabled(true));

    assert_eq!(
        only_target(&off, 50.0, 50.0).pointer_style(Point::new(50.0, 50.0)),
        PointerStyle::Automatic
    );
}

#[test]
fn an_offset_moves_where_the_content_is_hit_and_the_shift_to_undo_it_is_known() {
    let window = Window::fill(
        square()
            .on_pointer(|_| true)
            .frame(20.0, 20.0)
            .offset(30.0, 10.0),
    );
    let target = window.targets_at(45.0, 15.0).pop().expect("a handler");

    assert_eq!(window.tree.drawn_shift(target.id()), Point::new(30.0, 10.0));
    assert!(window.targets_at(5.0, 5.0).is_empty());
    assert_eq!(window.tree.drawn_shift(window.root), Point::default());
}

#[test]
fn a_handler_does_not_change_the_layout_of_its_view() {
    let plain = Window::new(square());
    let handled = Window::new(square().on_pointer(|_| false).on_scroll(|_| false));
    let size = |window: &Window| window.tree.frame(window.root);

    assert_eq!(size(&plain), size(&handled));
}

#[test]
fn a_press_event_is_consumed_by_the_handler_only_when_it_says_so() {
    let take = State::new(false);
    let flag = take.clone();
    let window = Window::new(square().on_pointer(move |_| flag.get()));
    let target = only_target(&window, 50.0, 50.0);
    let event = pointer(PointerKind::Down, 50.0, 50.0);

    assert_eq!(target.pointer(&event, FRAME), EventResult::NONE);

    take.set(true);

    assert_eq!(target.pointer(&event, FRAME), EventResult::consumed());
}

#[test]
fn a_click_handler_takes_a_press_inside_and_fires_on_the_release_inside() {
    let seen = Rc::new(RefCell::new(None));
    let window = Window::new(square().on_click({
        let seen = seen.clone();

        move |click| *seen.borrow_mut() = Some(*click)
    }));
    let target = only_target(&window, 30.0, 40.0);
    let mut down = pointer(PointerKind::Down, 30.0, 40.0);
    let mut up = pointer(PointerKind::Up, 30.0, 40.0);

    up.modifiers = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    down.modifiers = up.modifiers;

    let pressed = target.pointer(&down, FRAME);

    assert!(pressed.consumed && pressed.cancellable);

    let released = target.pointer(&up, FRAME);

    assert!(released.consumed && !released.cancellable);

    let click = seen.borrow().expect("a click");

    assert_eq!(click.location, Point::new(5.0, 15.0));
    assert_eq!(click.window_location, Point::new(30.0, 40.0));
    assert_eq!(click.button, PointerButton::Left);
    assert!(click.modifiers.shift);
    assert_eq!(click.click_count, 1);
}

#[test]
fn a_click_is_not_one_when_released_outside_or_after_a_cancel_or_without_a_press() {
    let clicks = Rc::new(Cell::new(0));
    let window = Window::new(square().on_click({
        let clicks = clicks.clone();

        move |_| clicks.set(clicks.get() + 1)
    }));
    let target = only_target(&window, 50.0, 50.0);

    target.pointer(&pointer(PointerKind::Down, 50.0, 50.0), FRAME);
    target.pointer(&pointer(PointerKind::Up, 90.0, 50.0), FRAME);
    target.pointer(&pointer(PointerKind::Down, 50.0, 50.0), FRAME);
    target.pointer(&pointer(PointerKind::Cancel, 50.0, 50.0), FRAME);
    target.pointer(&pointer(PointerKind::Up, 50.0, 50.0), FRAME);
    target.pointer(&pointer(PointerKind::Up, 50.0, 50.0), FRAME);

    assert_eq!(clicks.get(), 0);

    target.pointer(&pointer(PointerKind::Down, 50.0, 50.0), FRAME);
    target.pointer(&pointer(PointerKind::Up, 50.0, 50.0), FRAME);

    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_click_handler_takes_only_its_button() {
    let clicks = Rc::new(Cell::new(0));
    let window = Window::new(square().on_click_with(
        ClickOptions {
            button: PointerButton::Right,
            count: 1,
        },
        {
            let clicks = clicks.clone();

            move |_| clicks.set(clicks.get() + 1)
        },
    ));
    let target = only_target(&window, 50.0, 50.0);
    let mut left = pointer(PointerKind::Down, 50.0, 50.0);

    assert!(!target.pointer(&left, FRAME).consumed);

    left.kind = PointerKind::Up;
    target.pointer(&left, FRAME);

    assert_eq!(clicks.get(), 0);

    let mut right = pointer(PointerKind::Down, 50.0, 50.0);

    right.button = PointerButton::Right;

    assert!(target.pointer(&right, FRAME).consumed);

    right.kind = PointerKind::Up;
    target.pointer(&right, FRAME);

    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_double_click_handler_leaves_the_first_click_to_others_and_takes_every_second() {
    let doubles = Rc::new(Cell::new(0));
    let window = Window::new(square().on_double_click({
        let doubles = doubles.clone();

        move |_| doubles.set(doubles.get() + 1)
    }));
    let target = only_target(&window, 50.0, 50.0);
    let click = |count: u32| {
        let mut down = pointer(PointerKind::Down, 50.0, 50.0);

        down.click_count = count;

        let consumed = target.pointer(&down, FRAME).consumed;

        down.kind = PointerKind::Up;
        target.pointer(&down, FRAME);

        consumed
    };

    assert!(!click(1));
    assert_eq!(doubles.get(), 0);

    assert!(click(2));
    assert_eq!(doubles.get(), 1);

    assert!(click(3) && doubles.get() == 1);
    assert!(click(4) && doubles.get() == 2);
}

#[test]
fn activating_takes_a_click_or_space_or_enter_but_not_repeats_or_modifiers() {
    let activated = Rc::new(Cell::new(0));
    let window = Window::new(square().on_activate({
        let activated = activated.clone();

        move || activated.set(activated.get() + 1)
    }));
    let target = only_target(&window, 50.0, 50.0);

    assert!(target.focusable());

    target.pointer(&pointer(PointerKind::Down, 50.0, 50.0), FRAME);
    target.pointer(&pointer(PointerKind::Up, 50.0, 50.0), FRAME);

    assert_eq!(activated.get(), 1);

    for key in [Key::Space, Key::Enter] {
        assert!(target.key(&KeyEvent::new(KeyKind::Down, key)).consumed);
    }

    assert_eq!(activated.get(), 3);

    let mut repeat = KeyEvent::new(KeyKind::Down, Key::Space);

    repeat.repeat = true;

    assert!(target.key(&repeat).consumed);
    assert_eq!(activated.get(), 3);

    let mut shifted = KeyEvent::new(KeyKind::Down, Key::Space);

    shifted.modifiers.shift = true;

    assert!(!target.key(&shifted).consumed);
    assert!(!target.key(&KeyEvent::new(KeyKind::Up, Key::Space)).consumed);
    assert!(!target.key(&KeyEvent::new(KeyKind::Down, Key::Tab)).consumed);
    assert_eq!(activated.get(), 3);
}

#[test]
fn a_disabled_view_does_not_activate_and_is_not_a_stop() {
    let activated = Rc::new(Cell::new(0));
    let window = Window::new(
        square()
            .on_activate({
                let activated = activated.clone();

                move || activated.set(activated.get() + 1)
            })
            .disabled(true),
    );
    let target = only_target(&window, 50.0, 50.0);

    target.pointer(&pointer(PointerKind::Down, 50.0, 50.0), FRAME);
    target.pointer(&pointer(PointerKind::Up, 50.0, 50.0), FRAME);
    target.key(&KeyEvent::new(KeyKind::Down, Key::Space));

    assert_eq!(activated.get(), 0);
    assert!(!target.focusable());
}

#[test]
fn a_handler_made_for_each_mount_keeps_its_own_press() {
    let clicks = Rc::new(Cell::new(0));
    let view = square()
        .on_click({
            let clicks = clicks.clone();

            move |_| clicks.set(clicks.get() + 1)
        })
        .into_view();
    let one = Window::new(view.clone());
    let two = Window::new(view);
    let down = pointer(PointerKind::Down, 50.0, 50.0);
    let mut up = down;

    up.kind = PointerKind::Up;

    only_target(&one, 50.0, 50.0).pointer(&down, FRAME);
    only_target(&two, 50.0, 50.0).pointer(&up, FRAME);

    assert_eq!(
        clicks.get(),
        0,
        "a press in one window is not a click in another"
    );
}
