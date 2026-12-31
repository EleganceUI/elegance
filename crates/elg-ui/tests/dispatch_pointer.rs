//! How the pointer reaches handlers: the cases of the C++ click, hover, consumed, capture phase,
//! raw input, leaving and disabled tests that do not need controls or keys, and what the C++
//! dispatcher does that they do not pin down.

mod common;

use common::{Clock, Window, square};
use elg_geometry::Point;
use elg_paint::Color;
use elg_platform::{Modifiers, PointerButton, PointerSource};
use elg_reactive::{State, effect, flush_effects};
use elg_ui::{
    Button, EventExt, HStack, HoverDelay, LayoutExt, PointerKind, PointerStyle, Rectangle,
    ShapeExt, Spacer, StyleExt, VStack, View,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

fn push(log: &Log, text: &str) {
    log.borrow_mut().push(text.to_owned());
}

#[test]
fn a_click_reports_its_location_in_the_view_its_button_modifiers_and_count() {
    let seen = Rc::new(RefCell::new(None));
    let mut window = Window::new(square().on_click({
        let seen = seen.clone();

        move |click| *seen.borrow_mut() = Some(*click)
    }));

    window.move_to(30.0, 40.0);
    window.events.pointer_button(
        PointerKind::Down,
        Point::new(30.0, 40.0),
        PointerButton::Left,
        1,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    window.events.pointer_button(
        PointerKind::Up,
        Point::new(30.0, 40.0),
        PointerButton::Left,
        1,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );

    let click = seen.borrow_mut().take().expect("a click");

    assert_eq!(click.location, Point::new(5.0, 15.0));
    assert_eq!(click.window_location, Point::new(30.0, 40.0));
    assert_eq!(click.button, PointerButton::Left);
    assert!(click.modifiers.shift);
    assert_eq!(click.click_count, 1);

    window.click(90.0, 90.0);

    assert!(seen.borrow().is_none(), "a click outside is not one");
}

#[test]
fn a_click_handler_only_takes_its_button() {
    let left = Rc::new(Cell::new(0));
    let right = Rc::new(Cell::new(0));
    let mut window = Window::new(
        square()
            .on_click({
                let left = left.clone();

                move |_| left.set(left.get() + 1)
            })
            .on_click_with(
                {
                    let right = right.clone();

                    move |_| right.set(right.get() + 1)
                },
                |options| options.button(PointerButton::Right),
            ),
    );

    window.move_to(50.0, 50.0);
    window.button(PointerKind::Down, 50.0, 50.0, PointerButton::Right, 1);
    window.button(PointerKind::Up, 50.0, 50.0, PointerButton::Right, 1);

    assert_eq!((left.get(), right.get()), (0, 1));

    window.click(50.0, 50.0);

    assert_eq!((left.get(), right.get()), (1, 1));
}

#[test]
fn a_double_click_handler_lets_the_first_click_through_to_a_single_click_one() {
    let singles = Rc::new(Cell::new(0));
    let doubles = Rc::new(Cell::new(0));
    let mut window = Window::new(
        square()
            .on_double_click({
                let doubles = doubles.clone();

                move |_| doubles.set(doubles.get() + 1)
            })
            .padding(0.0)
            .on_click({
                let singles = singles.clone();

                move |_| singles.set(singles.get() + 1)
            }),
    );

    window.move_to(50.0, 50.0);

    for count in [1, 2] {
        window.button(PointerKind::Down, 50.0, 50.0, PointerButton::Left, count);
        window.button(PointerKind::Up, 50.0, 50.0, PointerButton::Left, count);
    }

    assert_eq!((singles.get(), doubles.get()), (1, 1));
}

#[test]
fn what_a_handler_writes_takes_effect_after_the_event() {
    let clicks = State::new(0);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let seen_in_handler = Rc::new(RefCell::new(Vec::new()));
    let scope = elg_reactive::Scope::new();

    scope.run(|| {
        let (clicks, seen) = (clicks, seen.clone());

        effect(move || seen.borrow_mut().push(clicks.get()));
    });

    let mut window = Window::new(square().on_click({
        let (seen, seen_in_handler) = (seen.clone(), seen_in_handler.clone());

        move |_| {
            clicks.set(clicks.get() + 1);
            *seen_in_handler.borrow_mut() = seen.borrow().clone();
        }
    }));

    window.click(30.0, 40.0);

    assert_eq!(*seen_in_handler.borrow(), [0]);
    assert_eq!(*seen.borrow(), [0], "waiting for the flush after the event");

    flush_effects();

    assert_eq!(*seen.borrow(), [0, 1]);
}

#[test]
fn enter_and_leave_are_told_at_once_and_hover_intent_waits() {
    let clock = Clock::start();
    let entered = Rc::new(Cell::new(0));
    let left = Rc::new(Cell::new(0));
    let intent = Rc::new(RefCell::new(None));
    let mut window = Window::top_leading(
        square()
            .on_pointer_enter({
                let entered = entered.clone();

                move || entered.set(entered.get() + 1)
            })
            .on_pointer_leave({
                let left = left.clone();

                move || left.set(left.get() + 1)
            })
            .on_hover_change({
                let intent = intent.clone();

                move |inside| *intent.borrow_mut() = Some(inside)
            })
            .hover_delay(HoverDelay {
                enter: 60.0,
                exit: 0.0,
            }),
    );

    window.move_to(20.0, 20.0);

    assert_eq!(entered.get(), 1);
    assert_eq!(*intent.borrow(), None, "still resting");
    assert_eq!(window.events.next_deadline(), Some(1060.0));

    clock.advance(30.0);
    window.events.tick();

    assert_eq!(*intent.borrow(), None, "not yet due");

    window.move_to(80.0, 80.0);

    assert_eq!(left.get(), 1);

    clock.advance(60.0);
    window.events.tick();

    assert_eq!(
        *intent.borrow(),
        None,
        "passed over: never counted as hovered"
    );
    assert_eq!(window.events.next_deadline(), None);
}

#[test]
fn hover_intent_is_told_once_the_delay_has_passed_and_the_exit_waits_too() {
    let clock = Clock::start();
    let told = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::top_leading(
        square()
            .on_hover_change({
                let told = told.clone();

                move |inside| told.borrow_mut().push(inside)
            })
            .hover_delay(HoverDelay {
                enter: 2.0,
                exit: 1.0,
            }),
    );

    window.move_to(20.0, 20.0);
    clock.advance(1.9);
    window.events.tick();

    assert!(told.borrow().is_empty());

    clock.advance(0.2);
    window.events.tick();

    assert_eq!(*told.borrow(), [true]);

    window.move_to(80.0, 80.0);
    window.events.tick();

    assert_eq!(*told.borrow(), [true], "the exit has to wait");

    // Back inside before it passed: the leave is taken back.
    clock.advance(0.5);
    window.move_to(20.0, 20.0);
    clock.advance(2.0);
    window.events.tick();

    assert_eq!(*told.borrow(), [true]);

    window.move_to(80.0, 80.0);
    clock.advance(1.0);
    window.events.tick();

    assert_eq!(*told.borrow(), [true, false]);
}

#[test]
fn moving_within_a_view_does_not_put_back_the_hover_that_is_due() {
    let clock = Clock::start();
    let told = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::top_leading(
        square()
            .on_hover_change({
                let told = told.clone();

                move |inside| told.borrow_mut().push(inside)
            })
            .hover_delay(HoverDelay {
                enter: 2.0,
                exit: 0.0,
            }),
    );

    window.move_to(20.0, 20.0);
    clock.advance(1.5);
    window.move_to(21.0, 20.0);
    clock.advance(0.6);
    window.events.tick();

    assert_eq!(*told.borrow(), [true]);
}

#[test]
fn leaves_are_told_innermost_first_and_enters_outermost_first() {
    let log: Log = Rc::default();
    let inner = |name: &'static str, log: &Log| {
        let log = log.clone();

        move |inside: bool| push(&log, &format!("{name} {inside}"))
    };
    let mut window = Window::top_leading(
        square()
            .on_hover_change(inner("inner", &log))
            .padding(0.0)
            .on_hover_change(inner("outer", &log)),
    );

    window.move_to(20.0, 20.0);

    assert_eq!(*log.borrow(), ["outer true", "inner true"]);

    log.borrow_mut().clear();
    window.move_to(80.0, 80.0);

    assert_eq!(*log.borrow(), ["inner false", "outer false"]);
}

#[test]
fn a_press_is_consumed_by_the_handler_under_it_and_not_by_nothing() {
    let clicks = Rc::new(Cell::new(0));
    let mut window = Window::new(square().on_click({
        let clicks = clicks.clone();

        move |_| clicks.set(clicks.get() + 1)
    }));

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    assert!(window.events.consumed());

    window.up(50.0, 50.0);

    assert!(window.events.consumed());
    assert_eq!(clicks.get(), 1);

    window.move_to(90.0, 90.0);
    window.down(90.0, 90.0);

    assert!(!window.events.consumed());

    window.up(90.0, 90.0);

    assert!(!window.events.consumed());
}

fn logger(
    log: &Log,
    name: &'static str,
    takes: bool,
) -> impl Fn(&elg_ui::PointerEvent) -> bool + 'static {
    let log = log.clone();

    move |event| match event.kind {
        PointerKind::Down => {
            push(&log, &format!("{name} down"));

            takes
        }
        PointerKind::Up => {
            push(&log, &format!("{name} up"));

            false
        }
        _ => false,
    }
}

#[test]
fn a_press_goes_through_capture_handlers_outside_in_then_bubble_handlers_inside_out() {
    let log: Log = Rc::default();
    let mut window = Window::fill(
        square()
            .on_pointer(logger(&log, "inner bubble", false))
            .on_pointer_capture(logger(&log, "inner capture", false))
            .padding(10.0)
            .on_pointer(logger(&log, "outer bubble", false))
            .on_pointer_capture(logger(&log, "outer capture", false))
            .frame(100.0, 100.0),
    );

    window.down(50.0, 50.0);

    assert_eq!(
        *log.borrow(),
        [
            "outer capture down",
            "inner capture down",
            "inner bubble down",
            "outer bubble down"
        ]
    );
}

#[test]
fn a_capture_handler_that_takes_a_press_keeps_it_from_the_views_inside_and_captures_it() {
    let log: Log = Rc::default();
    let mut window = Window::fill(
        square()
            .on_pointer(logger(&log, "inner", true))
            .padding(10.0)
            .on_pointer_capture(logger(&log, "outer", true))
            .frame(100.0, 100.0),
    );

    window.down(50.0, 50.0);
    window.up(50.0, 50.0);

    assert_eq!(*log.borrow(), ["outer down", "outer up"]);
}

#[test]
fn on_pointer_gets_view_local_events_and_a_consumed_down_captures_the_pointer() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(square().on_pointer({
        let seen = seen.clone();

        move |event| {
            seen.borrow_mut().push(*event);

            event.kind != PointerKind::Hover
        }
    }));

    window.move_to(30.0, 40.0);
    window.down(30.0, 40.0);
    // Outside, but captured.
    window.move_to(95.0, 95.0);
    window.up(95.0, 95.0);

    let seen = seen.borrow();
    let kinds: Vec<PointerKind> = seen.iter().map(|event| event.kind).collect();

    assert_eq!(
        kinds,
        [
            PointerKind::Hover,
            PointerKind::Down,
            PointerKind::Move,
            PointerKind::Up
        ]
    );
    assert_eq!(seen[1].location, Point::new(5.0, 15.0));
    assert_eq!(seen[1].window_location, Point::new(30.0, 40.0));
    assert_eq!(seen[2].location, Point::new(70.0, 70.0));
    assert_eq!(seen[2].window_location, Point::new(95.0, 95.0));
}

#[test]
fn a_press_taken_while_another_view_holds_the_pointer_cancels_that_views_press() {
    let log: Log = Rc::default();
    let mut window = Window::sized(
        HStack::new()
            .spacing(0.0)
            .child(
                square()
                    .on_pointer({
                        let log = log.clone();

                        move |event| match event.kind {
                            PointerKind::Down => {
                                push(&log, "down");

                                true
                            }
                            PointerKind::Cancel => {
                                push(&log, "cancel");

                                false
                            }
                            _ => false,
                        }
                    })
                    .frame(25.0, 50.0),
            )
            .child(
                square()
                    .on_pointer(|event| event.kind == PointerKind::Down)
                    .frame(25.0, 50.0),
            ),
        50.0,
        50.0,
    );

    window.down(12.0, 25.0);
    window.button(PointerKind::Down, 37.0, 25.0, PointerButton::Right, 1);

    assert_eq!(*log.borrow(), ["down", "cancel"]);
}

#[test]
fn the_pointer_leaving_the_window_ends_hover_and_keeps_a_press() {
    let log: Log = Rc::default();
    let mut window = Window::new(
        square()
            .on_hover_change({
                let log = log.clone();

                move |inside| push(&log, &format!("hover {inside}"))
            })
            .on_pointer({
                let log = log.clone();

                move |event| {
                    if event.kind == PointerKind::Up {
                        push(&log, "up");
                    }

                    event.kind == PointerKind::Down
                }
            }),
    );

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.events.pointer_left();

    assert!(!window.events.pointer_inside());
    assert_eq!(*log.borrow(), ["hover true", "hover false"]);

    // The release says the pointer is at that spot, so it is over the view again.
    window.up(50.0, 50.0);

    assert_eq!(
        *log.borrow(),
        ["hover true", "hover false", "hover true", "up"]
    );
}

#[test]
fn a_view_that_goes_during_a_press_hears_it_is_cancelled_and_nothing_after() {
    let log: Log = Rc::default();
    let mut window = Window::new(square().on_pointer({
        let log = log.clone();

        move |event| match event.kind {
            PointerKind::Down => {
                push(&log, "down");

                true
            }
            PointerKind::Cancel => {
                push(&log, "cancel");

                false
            }
            PointerKind::Up => {
                push(&log, "up");

                false
            }
            _ => false,
        }
    }));

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    let handler = window.targets_at(50.0, 50.0)[0].id();

    window.tree.remove(handler);
    window.changed();
    window.up(50.0, 50.0);

    assert_eq!(*log.borrow(), ["down", "cancel"]);
}

#[test]
fn a_hovered_view_that_goes_hears_the_pointer_left() {
    let told = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(square().on_hover_change({
        let told = told.clone();

        move |inside| told.borrow_mut().push(inside)
    }));

    window.move_to(50.0, 50.0);

    assert_eq!(*told.borrow(), [true]);

    let handler = window.targets_at(50.0, 50.0)[0].id();

    window.tree.remove(handler);
    window.changed();

    assert_eq!(*told.borrow(), [true, false]);
}

#[test]
fn a_view_that_is_removed_by_its_own_handler_goes_when_the_event_is_over() {
    let handler: Rc<RefCell<Option<elg_ui::ElementId>>> = Rc::default();
    let tree: Rc<RefCell<Option<elg_ui::TreeRef>>> = Rc::default();
    let mut window = Window::new(square().on_click({
        let (handler, tree) = (handler.clone(), tree.clone());

        move |_| {
            if let (Some(id), Some(tree)) = (*handler.borrow(), tree.borrow().as_ref()) {
                tree.remove(id);
                assert!(tree.contains(id), "still there while the event is going");
            }
        }
    }));

    *handler.borrow_mut() = Some(window.targets_at(50.0, 50.0)[0].id());
    *tree.borrow_mut() = Some(window.tree.clone());

    let id = handler.borrow().expect("a handler");

    window.click(50.0, 50.0);

    assert!(!window.tree.contains(id));
}

#[test]
fn a_disabled_views_clicks_pass_to_the_views_around_it_and_hover_goes_on() {
    let off = State::new(false);
    let inner = Rc::new(Cell::new(0));
    let outer = Rc::new(Cell::new(0));
    let hovers = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(
        square()
            .on_click({
                let inner = inner.clone();

                move |_| inner.set(inner.get() + 1)
            })
            .on_hover_change({
                let hovers = hovers.clone();

                move |inside| hovers.borrow_mut().push(inside)
            })
            .hover_delay(HoverDelay::default())
            .disabled(move || off.get())
            .on_click({
                let outer = outer.clone();

                move |_| outer.set(outer.get() + 1)
            }),
    );

    window.click(50.0, 50.0);

    assert_eq!((inner.get(), outer.get()), (1, 0));

    off.set(true);
    window.frame();
    window.move_to(5.0, 5.0);
    window.events.tick();
    window.click(50.0, 50.0);
    window.events.tick();

    assert_eq!((inner.get(), outer.get()), (1, 1));
    assert_eq!(*hovers.borrow(), [true, false, true]);

    off.set(false);
    window.frame();
    window.click(50.0, 50.0);

    assert_eq!((inner.get(), outer.get()), (2, 1));
}

#[test]
fn a_pressed_view_that_becomes_disabled_lets_go_of_the_pointer() {
    let off = State::new(false);
    let beside: Log = Rc::default();
    let mut window = Window::sized(
        HStack::new()
            .spacing(0.0)
            .child(
                square()
                    .on_activate(|_| {})
                    .disabled(move || off.get())
                    .frame(25.0, 50.0),
            )
            .child(
                square()
                    .on_pointer({
                        let beside = beside.clone();

                        move |event| {
                            push(&beside, &format!("{:?}", event.kind));

                            false
                        }
                    })
                    .frame(25.0, 50.0),
            ),
        50.0,
        50.0,
    );

    window.move_to(12.0, 25.0);
    window.down(12.0, 25.0);

    off.set(true);
    window.frame();
    beside.borrow_mut().clear();
    // Over the square beside it, which hears it once the first let go.
    window.move_to(37.0, 25.0);

    assert!(beside.borrow().contains(&"Hover".to_owned()), "{beside:?}");
}

#[test]
fn pressing_focuses_the_innermost_view_that_can_take_focus_without_the_ring_or_clears_it() {
    let mut window = Window::fill(
        HStack::new()
            .spacing(0.0)
            .child(square().focusable(true).frame(20.0, 20.0))
            .child(square().frame(20.0, 20.0))
            .child(square().focusable(true).frame(20.0, 20.0).focusable(false)),
    );
    let first = window.targets_at(10.0, 10.0)[0].id();

    window.click(10.0, 10.0);

    assert_eq!(window.focus.focused(), Some(first));
    assert!(!window.focus.ring_visible());

    // Nothing there can take focus.
    window.click(30.0, 10.0);

    assert_eq!(window.focus.focused(), None);

    window.click(10.0, 10.0);
    // Inside what is not focusable, focus stays where it is.
    window.click(50.0, 10.0);

    assert_eq!(window.focus.focused(), Some(first));
}

#[test]
fn a_press_focuses_before_the_handlers_hear_it() {
    let focus: Rc<RefCell<Option<elg_ui::FocusManager>>> = Rc::default();
    let focused_at_press = Rc::new(Cell::new(None));
    let mut window = Window::new(square().focusable(true).on_pointer({
        let (focus, focused) = (focus.clone(), focused_at_press.clone());

        move |event| {
            if event.kind == PointerKind::Down {
                let has_focus = focus.borrow().as_ref().and_then(|f| f.focused()).is_some();

                focused.set(Some(has_focus));
            }

            false
        }
    }));

    *focus.borrow_mut() = Some(window.focus.clone());

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);

    assert_eq!(focused_at_press.get(), Some(true));
}

#[test]
fn a_handler_inside_an_offset_is_given_the_pointer_where_it_was_laid_out() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::fill(
        square()
            .on_pointer({
                let seen = seen.clone();

                move |event| {
                    seen.borrow_mut().push(event.location);

                    false
                }
            })
            .frame(20.0, 20.0)
            .offset(30.0, 10.0),
    );

    // Laid out at the corner and drawn 30 over and 10 down, so (45, 15) is (15, 5) in the view.
    window.move_to(45.0, 15.0);

    assert_eq!(*seen.borrow(), [Point::new(15.0, 5.0)]);
}

#[test]
fn a_view_that_becomes_disabled_loses_focus_and_a_press_does_not_give_it_back() {
    let off = State::new(false);
    let mut window = Window::new(square().focusable(true).disabled(move || off.get()));

    window.click(50.0, 50.0);

    assert!(window.focus.focused().is_some());

    off.set(true);
    window.frame();

    assert_eq!(window.focus.focused(), None);

    window.click(50.0, 50.0);

    assert_eq!(window.focus.focused(), None);
}

#[test]
fn the_pointer_style_is_the_innermost_that_is_not_automatic_and_follows_the_captor() {
    let mut window = Window::new(
        square()
            .pointer_style(PointerStyle::Text)
            .on_pointer(|event| event.kind == PointerKind::Down)
            .padding(0.0)
            .pointer_style(PointerStyle::Pointer),
    );

    window.move_to(50.0, 50.0);

    assert_eq!(window.events.pointer_style(), PointerStyle::Text);

    // Over what has no style of its own the views around decide, and with none it is the arrow.
    window.move_to(90.0, 90.0);

    assert_eq!(window.events.pointer_style(), PointerStyle::Arrow);

    window.move_to(50.0, 50.0);
    window.down(50.0, 50.0);
    window.move_to(90.0, 90.0);

    assert_eq!(
        window.events.pointer_style(),
        PointerStyle::Pointer,
        "along the view the press is captured by, wherever the pointer is"
    );
}

#[test]
fn only_the_innermost_handler_decides_whether_a_press_moves_the_window() {
    let area = Window::new(square().window_drag_area(true));
    let control_inside = Window::new(square().on_click(|_| {}).window_drag_area(true));
    let area_inside = Window::new(square().window_drag_area(true).on_click(|_| {}));
    let at = Point::new(50.0, 50.0);

    assert!(area.events.drags_window_at(at));
    assert!(
        !control_inside.events.drags_window_at(at),
        "a control inside a drag area takes its clicks"
    );
    assert!(area_inside.events.drags_window_at(at));
    assert!(!area.events.drags_window_at(Point::new(5.0, 5.0)));
}

#[test]
fn drag_areas_match_hit_testing_with_controls_and_nested_areas() {
    let contains = |rects: &[elg_geometry::Rect], point: Point| {
        rects.iter().any(|r| {
            point.x >= r.x && point.x < r.x + r.width && point.y >= r.y && point.y < r.y + r.height
        })
    };

    let area = Window::new(square().window_drag_area(true));
    let control_inside = Window::new(square().on_click(|_| {}).window_drag_area(true));
    let area_inside = Window::new(square().window_drag_area(true).on_click(|_| {}));
    let bar_with_button = Window::sized(
        HStack::new()
            .spacing(0.0)
            .child(square().frame(40.0, 40.0).on_click(|_| {}))
            .child(Spacer::new())
            .window_drag_area(true),
        200.0,
        100.0,
    );
    let at = Point::new(50.0, 50.0);

    assert!(contains(&area.events.drag_areas(), at));
    assert!(!contains(&area.events.drag_areas(), Point::new(5.0, 5.0)));
    assert!(!contains(&control_inside.events.drag_areas(), at));
    assert!(contains(&area_inside.events.drag_areas(), at));

    let bar_areas = bar_with_button.events.drag_areas();

    assert!(
        !bar_with_button
            .events
            .drags_window_at(Point::new(20.0, 20.0))
    );
    assert!(
        bar_with_button
            .events
            .drags_window_at(Point::new(150.0, 20.0))
    );
    assert!(
        !contains(&bar_areas, Point::new(20.0, 20.0)),
        "button inside drag bar is carved out"
    );
    assert!(
        contains(&bar_areas, Point::new(150.0, 20.0)),
        "open spacer inside drag bar remains draggable"
    );

    let shaped_control = Window::sized(
        HStack::new()
            .spacing(0.0)
            .child(Spacer::new().frame(80.0, 40.0))
            .content_shape(Rectangle)
            .on_click(|_| {})
            .window_drag_area(true),
        200.0,
        100.0,
    );

    assert!(
        !shaped_control
            .events
            .drags_window_at(Point::new(40.0, 20.0))
            && !contains(&shaped_control.events.drag_areas(), Point::new(40.0, 20.0)),
        "content_shape inside on_click blocks dragging across empty gaps too"
    );
}

#[test]
fn a_view_that_a_handler_disables_lets_go_of_the_pointer_before_the_next_event() {
    let off = State::new(false);
    let log: Log = Rc::default();
    let beside: Log = Rc::default();
    let mut window = Window::sized(
        HStack::new()
            .spacing(0.0)
            .child(
                square()
                    .on_pointer({
                        let (off, log) = (off, log.clone());

                        move |event| {
                            push(&log, &format!("{:?}", event.kind));

                            if event.kind == PointerKind::Down {
                                off.set(true);
                            }

                            event.kind == PointerKind::Down
                        }
                    })
                    .disabled(move || off.get())
                    .frame(25.0, 50.0),
            )
            .child(
                square()
                    .on_pointer({
                        let beside = beside.clone();

                        move |event| {
                            push(&beside, &format!("{:?}", event.kind));

                            false
                        }
                    })
                    .frame(25.0, 50.0),
            ),
        50.0,
        50.0,
    );

    window.move_to(12.0, 25.0);
    window.down(12.0, 25.0);

    // As the app does after each event, and no more than that: no frame of its own.
    flush_effects();
    beside.borrow_mut().clear();
    window.move_to(37.0, 25.0);

    assert_eq!(*log.borrow(), ["Hover", "Down", "Cancel"]);
    assert!(beside.borrow().contains(&"Hover".to_owned()), "{beside:?}");
}

#[test]
fn the_modifiers_held_as_the_pointer_moves_are_told_with_the_move() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::new(square().on_pointer({
        let seen = seen.clone();

        move |event| {
            seen.borrow_mut().push((event.kind, event.modifiers.shift));

            event.kind == PointerKind::Down
        }
    }));
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    window
        .events
        .pointer_moved_with(Point::new(50.0, 50.0), shift);
    window.down(50.0, 50.0);
    window
        .events
        .pointer_moved_with(Point::new(51.0, 50.0), shift);

    assert_eq!(
        *seen.borrow(),
        [
            (PointerKind::Hover, true),
            (PointerKind::Down, false),
            (PointerKind::Move, true)
        ]
    );
}

/// The places in a window with `view` in it, which has a handler around it as most of an app does, where a press moves
/// the window and the drag areas say that it does not, or the other way around.
fn misplaced_drag_areas(view: View) -> Vec<(f32, f32)> {
    let window = Window::sized(VStack::new().child(view).on_click(|_| {}), 200.0, 100.0);
    let areas = window.events.drag_areas();

    (0..50)
        .flat_map(|x| (0..25).map(move |y| (x as f32 * 4.0 + 2.0, y as f32 * 4.0 + 2.0)))
        .filter(|&(x, y)| {
            let given = areas.iter().any(|area| {
                (area.x..area.x + area.width).contains(&x)
                    && (area.y..area.y + area.height).contains(&y)
            });

            given != window.events.drags_window_at(Point::new(x, y))
        })
        .collect()
}

fn drag_bar() -> View {
    HStack::new()
        .spacing(0.0)
        .child(square().frame(40.0, 40.0).on_click(|_| {}))
        .child(Spacer::new())
        .frame(200.0, 40.0)
        .window_drag_area(true)
}

#[test]
fn a_drag_area_moves_the_window_over_its_background() {
    assert_eq!(
        misplaced_drag_areas(drag_bar().background(Color::BLACK)),
        []
    );
}

#[test]
fn a_drag_area_moves_the_window_within_an_outline() {
    // Not on the line, which is thinner than what is looked at.
    let outline = Rectangle.stroke_border(Color::BLACK, 1.0);

    assert_eq!(misplaced_drag_areas(drag_bar().overlay(outline)), []);
}

#[test]
fn what_is_over_a_drag_area_takes_the_press() {
    let over = Rectangle.fill(Color::BLACK).frame(60.0, 20.0);

    assert_eq!(misplaced_drag_areas(drag_bar().overlay(over)), []);
}

/// How often a button was pressed, and the handler of double clicks on what `around` makes of it was called, after a
/// double click in the middle.
fn double_clicked(around: impl Fn(View) -> View) -> (i32, i32) {
    let presses = Rc::new(Cell::new(0));
    let doubles = Rc::new(Cell::new(0));
    let (pressed, doubled) = (presses.clone(), doubles.clone());
    let button = Button::new(square(), move || pressed.set(pressed.get() + 1)).padding(0.0);
    let mut window =
        Window::new(around(button).on_double_click(move |_| doubled.set(doubled.get() + 1)));

    window.move_to(50.0, 50.0);

    for count in [1, 2] {
        window.button(PointerKind::Down, 50.0, 50.0, PointerButton::Left, count);
        window.button(PointerKind::Up, 50.0, 50.0, PointerButton::Left, count);
    }

    (presses.get(), doubles.get())
}

#[test]
fn a_double_click_handler_on_a_control_takes_the_second_click_from_it() {
    assert_eq!(double_clicked(|button| button), (1, 1));
}

#[test]
fn a_double_click_handler_on_a_decorated_control_takes_the_second_click_from_it() {
    let line = || Rectangle.stroke_border(Color::BLACK, 1.0);

    assert_eq!(double_clicked(|button| button.overlay(line())), (1, 1));
    assert_eq!(
        double_clicked(|button| button.background_view(square())),
        (1, 1)
    );
    assert_eq!(double_clicked(|button| button.mask(square())), (1, 1));

    // The control is what decorates something else here, and keeps its clicks.
    assert_eq!(double_clicked(|button| square().overlay(button)), (2, 0));
}

#[test]
fn a_control_among_others_keeps_the_second_click_from_a_handler_around_them() {
    let presses = Rc::new(Cell::new(0));
    let doubles = Rc::new(Cell::new(0));
    let (pressed, doubled) = (presses.clone(), doubles.clone());
    let row = HStack::new()
        .spacing(0.0)
        .child(Button::new(square(), move || pressed.set(pressed.get() + 1)).frame(25.0, 50.0))
        .child(square().frame(25.0, 50.0))
        .on_double_click(move |_| doubled.set(doubled.get() + 1));
    let mut window = Window::new(row);

    window.move_to(30.0, 50.0);

    for count in [1, 2] {
        window.button(PointerKind::Down, 30.0, 50.0, PointerButton::Left, count);
        window.button(PointerKind::Up, 30.0, 50.0, PointerButton::Left, count);
    }

    assert_eq!((presses.get(), doubles.get()), (2, 0));
}

#[test]
fn nothing_else_is_hovered_while_a_view_has_the_press() {
    let (first, second) = (State::new(false), State::new(false));
    let half = |hovered: State<bool>| square().frame(25.0, 50.0).on_click(|_| {}).hovered(hovered);
    let mut window = Window::new(
        HStack::new()
            .spacing(0.0)
            .child(half(first))
            .child(half(second)),
    );

    window.move_to(30.0, 50.0);
    window.down(30.0, 50.0);
    window.move_to(60.0, 50.0);

    assert_eq!((first.peek(), second.peek()), (false, false), "held");

    window.move_to(30.0, 50.0);

    assert_eq!((first.peek(), second.peek()), (true, false), "and back");

    window.move_to(60.0, 50.0);
    window.up(60.0, 50.0);

    assert_eq!((first.peek(), second.peek()), (false, true), "let go");
}

#[test]
fn a_press_that_another_button_gave_to_another_view_is_on_that_view_and_what_is_around_it() {
    let (first, second) = (State::new(false), State::new(false));
    let half = |around: State<bool>| {
        VStack::new()
            .child(
                square()
                    .on_pointer(|event| event.kind == PointerKind::Down)
                    .frame(25.0, 50.0),
            )
            .hovered(around)
    };
    let mut window = Window::new(
        HStack::new()
            .spacing(0.0)
            .child(half(first))
            .child(half(second)),
    );

    window.move_to(30.0, 50.0);
    window.down(30.0, 50.0);
    window.move_to(60.0, 50.0);

    assert_eq!((first.peek(), second.peek()), (false, false), "held");

    window.button(PointerKind::Down, 60.0, 50.0, PointerButton::Right, 1);

    assert_eq!((first.peek(), second.peek()), (false, true), "taken");

    window.move_to(30.0, 50.0);

    assert_eq!((first.peek(), second.peek()), (false, false), "and held");
}

#[test]
fn what_a_press_was_carried_over_is_hovered_once_it_is_cancelled() {
    let (first, second) = (State::new(false), State::new(false));
    let half = |hovered: State<bool>| square().frame(25.0, 50.0).on_click(|_| {}).hovered(hovered);
    let mut window = Window::new(
        HStack::new()
            .spacing(0.0)
            .child(half(first))
            .child(half(second)),
    );

    window.move_to(30.0, 50.0);
    window.down(30.0, 50.0);
    window.move_to(60.0, 50.0);
    window.events.pointer_cancel(
        Point::new(60.0, 50.0),
        PointerButton::Left,
        PointerSource::Mouse,
    );

    assert_eq!((first.peek(), second.peek()), (false, true));
}
