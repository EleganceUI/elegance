//! Keyboard focus: what can take it, the order of Tab, and the views that follow it. The cases are
//! those of the C++ tab order tests, as far as they do not need Tab itself, which the tests of the
//! dispatcher do.

mod common;

use common::{Stops, Window, small_square as square};
use elg_reactive::State;
use elg_ui::{EventExt, FocusRole, HStack, If, VStack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[test]
fn the_order_is_the_stops_in_tree_order_and_a_scope_with_nothing_inside_is_one() {
    let stops = Stops::new();
    let empty = State::new(false);
    let around_b = State::new(false);
    let window = Window::fill(
        HStack::new()
            .child(stops.stop("a"))
            .child(square().focused(empty.binding()))
            .child(stops.stop("b").focused(around_b.binding()))
            .child(stops.stop("c")),
    );
    let order = window.focus.order(window.root);

    // a, the empty scope, b (and not the scope around it), c.
    assert_eq!(order.len(), 4);

    let roles: Vec<FocusRole> = order
        .iter()
        .map(|id| {
            window
                .tree
                .event_target(*id)
                .expect("a handler")
                .focus_role()
        })
        .collect();

    assert_eq!(
        roles,
        [
            FocusRole::Plain,
            FocusRole::Scope,
            FocusRole::Plain,
            FocusRole::Plain
        ]
    );

    // The scope around b is above its stop and is not a stop itself.
    let around_b = window.tree.parent(order[2]).expect("the scope around b");

    assert_eq!(
        window
            .tree
            .event_target(around_b)
            .expect("a handler")
            .focus_role(),
        FocusRole::Scope
    );
    assert!(!order.contains(&around_b));
}

#[test]
fn focusing_a_stop_tells_its_handler_and_the_scopes_around_it() {
    let stops = Stops::new();
    let empty = State::new(false);
    let around_b = State::new(false);
    let window = Window::fill(
        HStack::new()
            .child(stops.stop("a"))
            .child(square().focused(empty.binding()))
            .child(stops.stop("b").focused(around_b.binding()))
            .child(stops.stop("c")),
    );
    let order = window.focus.order(window.root);

    window.focus.focus(Some(order[0]), true, true);

    assert_eq!(stops.log(), ["+a"]);
    assert!(!empty.get() && !around_b.get());

    window.focus.focus(Some(order[1]), true, true);

    assert!(empty.get(), "the empty scope has focus itself");
    assert_eq!(stops.log(), ["+a", "-a"]);

    window.focus.focus(Some(order[2]), true, true);

    assert_eq!(stops.log(), ["+a", "-a", "+b"]);
    assert!(!empty.get(), "focus left the empty scope");
    assert!(around_b.get(), "focus is inside the scope around b");

    window.focus.focus(Some(order[3]), true, true);

    assert_eq!(stops.log().last().map(String::as_str), Some("+c"));
    assert!(!around_b.get());
}

#[test]
fn one_walk_asks_each_stop_once_however_many_scopes_are_around_it() {
    let stops = Stops::new();
    let flags: Vec<State<bool>> = (0..24).map(|_| State::new(false)).collect();
    let mut view = stops.stop("inner");

    for flag in &flags {
        view = view.focused(flag.binding());
    }

    let window = Window::fill(view);

    stops.asked.set(0);

    let order = window.focus.order(window.root);

    assert_eq!(order.len(), 1);
    assert!(stops.asked.get() <= 2, "asked {} times", stops.asked.get());
}

#[test]
fn nothing_inside_a_view_that_is_not_focusable_is_a_stop_but_it_counts_for_the_scopes_around() {
    let stops = Stops::new();
    let flag = State::new(false);
    let window = Window::fill(
        VStack::new()
            .child(stops.stop("blocked").focusable(false))
            .child(stops.stop("open"))
            .focused(flag.binding()),
    );
    let order = window.focus.order(window.root);

    assert_eq!(order.len(), 1);

    window.focus.focus(Some(order[0]), true, true);

    assert_eq!(stops.log(), ["+open"]);

    // The scope is not a stop of its own either: a stop that is blocked is still something in it.
    let blocked_only = State::new(false);
    let window = Window::fill(
        stops
            .stop("blocked")
            .focusable(false)
            .focused(blocked_only.binding()),
    );

    assert!(window.focus.order(window.root).is_empty());
}

#[test]
fn a_view_with_no_handler_cannot_take_focus() {
    let window = Window::fill(square());

    assert!(!window.focus.focus(Some(window.root), true, false));
    assert_eq!(window.focus.focused(), None);
}

#[test]
fn the_ring_shows_for_focus_that_is_not_a_press_and_focus_says_whether_it_came_by_tab() {
    let stops = Stops::new();
    let window = Window::fill(stops.stop("a"));
    let a = window.focus.order(window.root)[0];

    assert!(window.focus.focus(Some(a), false, false));
    assert!(!window.focus.ring_visible());
    assert!(!window.focus.navigated());

    // The same element again only changes the ring.
    assert!(window.focus.focus(Some(a), true, true));
    assert!(window.focus.ring_visible());
    assert!(window.focus.navigated());
    assert!(!window.focus.focus(Some(a), true, true));
    assert_eq!(stops.log(), ["+a"]);

    assert!(window.focus.focus(None, false, false));
    assert_eq!(window.focus.focused(), None);
    assert_eq!(stops.log(), ["+a", "-a"]);
}

#[test]
fn what_follows_focus_is_set_when_focus_moves_in_and_out() {
    let stops = Stops::new();
    let inside = State::new(false);
    let window = Window::fill(
        HStack::new()
            .child(stops.stop("in").focused(inside.binding()))
            .child(stops.stop("out")),
    );
    let order = window.focus.order(window.root);

    window.focus.focus(Some(order[0]), false, false);

    assert!(inside.get());

    window.focus.focus(Some(order[1]), false, false);

    assert!(!inside.get());
}

#[test]
fn setting_what_follows_focus_moves_focus_in_with_the_ring_or_takes_it_away() {
    let stops = Stops::new();
    let inside = State::new(false);
    let window = Window::fill(
        HStack::new()
            .child(stops.stop("out"))
            .child(stops.stop("in").focused(inside.binding())),
    );

    inside.set(true);
    elg_reactive::flush_effects();

    let focused = window.focus.focused().expect("focus moved in");

    assert_eq!(
        Some(focused),
        window.focus.order(window.root).get(1).copied()
    );
    assert!(window.focus.ring_visible());
    assert!(!window.focus.navigated());

    inside.set(false);
    elg_reactive::flush_effects();

    assert_eq!(window.focus.focused(), None);
    assert_eq!(stops.log(), ["+in", "-in"]);
}

#[test]
fn what_follows_focus_leaves_focus_alone_when_it_is_already_where_it_says() {
    let stops = Stops::new();
    let inside = State::new(false);
    let window = Window::fill(stops.stop("in").focused(inside.binding()));
    let stop = window.focus.order(window.root)[0];

    window.focus.focus(Some(stop), false, false);

    // Focus came first and set the state; the state's effect finds nothing to do, so the ring that
    // focus came without stays hidden.
    elg_reactive::flush_effects();

    assert!(inside.get());
    assert!(!window.focus.ring_visible());
    assert_eq!(stops.log(), ["+in"]);
}

#[test]
fn asking_to_be_focused_with_nothing_to_focus_inside_changes_nothing() {
    let inside = State::new(false);
    let window = Window::fill(
        VStack::new()
            .child(square())
            .child(square().focusable(false))
            .focused(inside.binding()),
    );
    let order = window.focus.order(window.root);

    // Nothing inside can take focus, so the scope takes it itself.
    assert_eq!(order.len(), 1);

    inside.set(true);
    elg_reactive::flush_effects();

    assert_eq!(window.focus.focused(), Some(order[0]));
}

#[test]
fn focus_is_nowhere_when_its_element_is_removed_and_what_followed_it_is_told() {
    let stops = Stops::new();
    let inside = State::new(false);
    let window = Window::fill(stops.stop("in").focused(inside.binding()));
    let stop = window.focus.order(window.root)[0];

    window.focus.focus(Some(stop), false, false);

    assert!(inside.get());

    window.tree.remove(stop);

    assert_eq!(window.focus.focused(), None);

    window.focus.release_gone();
    elg_reactive::flush_effects();

    assert!(!inside.get());
}

#[test]
fn the_first_focusable_is_inside_in_tree_order_and_a_blocked_view_is_skipped() {
    let stops = Stops::new();
    let window = Window::fill(
        VStack::new()
            .child(square())
            .child(stops.stop("blocked").focusable(false))
            .child(stops.stop("first"))
            .child(stops.stop("second")),
    );
    let order = window.focus.order(window.root);

    assert_eq!(order.len(), 2);
    assert_eq!(window.focus.first_focusable(window.root), Some(order[0]));

    let none = Window::fill(square());

    assert_eq!(none.focus.first_focusable(none.root), None);
}

#[test]
fn contains_focus_is_true_for_the_focused_element_and_what_is_around_it() {
    let stops = Stops::new();
    let window = Window::fill(HStack::new().child(stops.stop("a")).child(stops.stop("b")));
    let order = window.focus.order(window.root);

    assert!(!window.focus.contains_focus(window.root));

    window.focus.focus(Some(order[0]), false, false);

    assert!(window.focus.contains_focus(window.root));
    assert!(window.focus.contains_focus(order[0]));
    assert!(!window.focus.contains_focus(order[1]));
}

#[test]
fn a_frame_is_asked_for_when_focus_moves() {
    let stops = Stops::new();
    let window = Window::fill(stops.stop("a"));
    let a = window.focus.order(window.root)[0];

    window.tree.take_changed();
    window.focus.focus(Some(a), false, false);

    assert!(window.tree.take_changed());
}

#[test]
fn a_scope_around_a_scope_is_not_a_stop() {
    let outer = State::new(false);
    let inner = State::new(false);
    let window = Window::fill(square().focused(inner.binding()).focused(outer.binding()));
    let order = window.focus.order(window.root);

    assert_eq!(order.len(), 1);

    window.focus.focus(Some(order[0]), true, true);

    assert!(inner.get() && outer.get());
}

#[test]
fn a_watch_of_a_scope_that_is_removed_is_dropped_without_being_told() {
    let stops = Stops::new();
    let window = Window::fill(stops.stop("a"));
    let stop = window.focus.order(window.root)[0];
    let told = Rc::new(Cell::new(0));

    window.focus.watch(stop, {
        let told = told.clone();

        move |_| told.set(told.get() + 1)
    });
    window.focus.focus(Some(stop), false, false);

    assert_eq!(told.get(), 1);

    window.tree.remove(stop);
    window.focus.release_gone();

    assert_eq!(told.get(), 1);
}

#[test]
fn a_handler_that_moves_focus_as_it_loses_it_is_not_told_it_gained_what_it_no_longer_has() {
    let stops = Stops::new();
    let focus_of_window: Rc<RefCell<Option<elg_ui::FocusManager>>> = Rc::default();
    let elsewhere: Rc<Cell<Option<elg_ui::ElementId>>> = Rc::default();

    struct Moves {
        focus: Rc<RefCell<Option<elg_ui::FocusManager>>>,
        to: Rc<Cell<Option<elg_ui::ElementId>>>,
    }

    impl elg_ui::EventHandler for Moves {
        fn focusable(&self) -> bool {
            true
        }

        fn focus(&mut self, focused: bool) -> elg_ui::EventResult {
            if !focused && let Some(focus) = self.focus.borrow().as_ref() {
                focus.focus(self.to.get(), false, false);
            }

            elg_ui::EventResult::NONE
        }
    }

    let window = Window::fill(
        HStack::new()
            .child(square().with_handler({
                let (focus, to) = (focus_of_window.clone(), elsewhere.clone());

                move || Moves {
                    focus: focus.clone(),
                    to: to.clone(),
                }
            }))
            .child(stops.stop("b"))
            .child(stops.stop("c")),
    );
    let order = window.focus.order(window.root);

    *focus_of_window.borrow_mut() = Some(window.focus.clone());
    elsewhere.set(Some(order[2]));

    window.focus.focus(Some(order[0]), false, false);
    window.focus.focus(Some(order[1]), false, false);

    assert_eq!(window.focus.focused(), Some(order[2]));
    assert_eq!(
        stops.log(),
        ["-b", "+c"],
        "b was not told it gained focus it lost at once"
    );
}

#[test]
fn a_view_that_takes_focus_has_the_ring_drawn_around_it_when_focus_came_by_tab_and_not_by_a_press()
{
    use elg_geometry::{Point, ProposedSize, Rect};
    use elg_platform::Key;
    use elg_render::display::Command;
    use elg_ui::KeyKind;

    let mut window = Window::fill(common::small_square().focusable(true));
    let commands = |window: &Window| {
        window
            .tree
            .size_that_fits(window.root, ProposedSize::unspecified());
        window
            .tree
            .place(window.root, Point::default(), ProposedSize::unspecified());
        window.tree.paint(window.root, 1.0).commands
    };

    window.click(10.0, 10.0);

    assert!(window.focus.focused().is_some());
    assert!(!window.focus.ring_visible());
    assert_eq!(commands(&window).len(), 1, "no ring for a press");

    window.focus.focus(None, false, false);
    window.key(KeyKind::Down, Key::Tab);

    let commands = commands(&window);

    assert_eq!(commands.len(), 2);

    let Command::Rect(ring) = &commands[1] else {
        panic!("the ring comes last: {commands:?}");
    };

    assert_eq!(ring.rect, Rect::new(-5.0, -5.0, 30.0, 30.0));
    assert_eq!(ring.border_width, 2.0);
    assert_eq!(ring.radii.top_left, 0.0, "the square has no round corners");
}

#[test]
fn a_view_that_begins_with_focus_has_it_inside_one_that_has_it_already() {
    let stops = Stops::new();
    let (open, around, inside) = (State::new(false), State::new(false), State::new(true));
    let field = stops.stop("field").focused(inside.binding());
    let mut window = Window::fill(
        VStack::new()
            .child(stops.stop("button"))
            .child(If::new(open, field))
            .focused(around.binding()),
    );

    around.set(true);
    window.frame();
    assert_eq!(stops.log(), ["+button"]);

    open.set(true);
    window.frame();

    assert_eq!(stops.log(), ["+button", "-button", "+field"]);
    assert!(around.peek() && inside.peek());
}
