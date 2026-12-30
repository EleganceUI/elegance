//! Where a menu or a popover is while what it is for moves: it goes with that, and closes once that is out of sight.

mod common;

use common::{Window, small_square, square};
use elg_geometry::{Point, Rect};
use elg_platform::{Key, PointerButton};
use elg_reactive::State;
use elg_ui::{
    ElementId, EventExt, FloatingBoundary, FloatingDismiss, If, IntoView, KeyEvent, KeyKind,
    LayoutExt, MenuItem, OverlayExt, PointerKind, Rectangle, ScrollEvent, ScrollView, StyleExt,
    Submenu, VStack, View, ZStack, when, window_layer,
};

/// Lays the window out and paints it, which is when a menu hears that what it is for moved, and does what came of it.
fn frame(window: &mut Window) {
    for _ in 0..2 {
        window.frame();
        window.relayout();
        window.tree.paint(window.root, 1.0);
    }

    window.changed();
}

/// Where the items of the menus that are open are.
fn items(window: &Window) -> Vec<Rect> {
    fn within(window: &Window, id: ElementId, found: &mut Vec<Rect>) {
        if window.tree.name(id) == Some("MenuItem") {
            found.extend(window.tree.frame(id));
        } else {
            for child in window.tree.children(id) {
                within(window, child, found);
            }
        }
    }

    let mut found = Vec::new();

    within(window, window.root, &mut found);

    found
}

/// Where the item of the menu that is open is.
fn item(window: &Window) -> Option<Rect> {
    items(window).first().copied()
}

fn copy() -> View {
    MenuItem::new("Copy", || {}).into_view()
}

/// A window of 400 by 300 with `view` in it.
fn window(view: impl IntoView) -> Window {
    let mut window = Window::sized(window_layer(view.into_view()), 400.0, 300.0);

    frame(&mut window);

    window
}

fn right_click(window: &mut Window, x: f32, y: f32) {
    window.button(PointerKind::Down, x, y, PointerButton::Right, 1);
    window.button(PointerKind::Up, x, y, PointerButton::Right, 1);
    frame(window);
}

fn scroll(window: &mut Window, by: f32) {
    let mut event = ScrollEvent::new(Point::new(390.0, 290.0), 0.0, by);

    event.precise = true;
    window.events.scroll(event);
    frame(window);
}

/// `row`, 40 high, with something `above` high over it and enough below it to scroll.
fn in_a_list(above: f32, row: impl IntoView) -> ScrollView {
    ScrollView::new(
        VStack::new()
            .spacing(0.0)
            .child(square().frame(400.0, above))
            .child(row.into_view().frame(400.0, 40.0))
            .child(square().frame(400.0, 2000.0)),
    )
}

/// Scrolls until the place that the menu was opened at is just in sight, and then until it is not.
fn follows_until_out_of_sight(window: &mut Window, from_the_top: f32) {
    let opened = item(window).expect("the menu is open");

    scroll(window, 30.0);

    let moved = item(window).expect("it is still open");

    assert_eq!((moved.x, moved.y), (opened.x, opened.y - 30.0));

    scroll(window, from_the_top - 31.0);
    assert!(item(window).is_some(), "a point of it is left");

    scroll(window, 2.0);
    assert_eq!(item(window), None, "nothing is left of what it is for");
}

#[test]
fn a_menu_at_the_pointer_moves_with_the_row_it_was_opened_on_and_closes_when_that_is_out_of_sight()
{
    let mut window = window(in_a_list(100.0, square().context_menu(copy)));

    right_click(&mut window, 60.0, 120.0);

    follows_until_out_of_sight(&mut window, 120.0);
}

#[test]
fn a_menu_of_a_scroll_view_moves_with_what_is_scrolled_in_it() {
    let mut window = window(in_a_list(100.0, square()).context_menu(copy));

    scroll(&mut window, 10.0);
    right_click(&mut window, 60.0, 120.0);

    follows_until_out_of_sight(&mut window, 120.0);
}

#[test]
fn the_menu_of_a_button_closes_once_nothing_of_the_button_is_in_sight() {
    let button = common::menu_button("File", copy)
        .into_view()
        .frame(400.0, 40.0);
    let mut window = window(in_a_list(100.0, button));

    window.click(200.0, 120.0);
    frame(&mut window);

    // It has its own height in the middle of the 40 points.
    assert!(item(&window).is_some());
    scroll(&mut window, 100.0);
    assert!(item(&window).is_some());
    scroll(&mut window, 40.0);
    assert_eq!(item(&window), None);
}

/// A row 100 down in a list, which shows `content` while `shown` is on.
fn with_a_popover(shown: State<bool>, out_of_sight: bool) -> Window {
    let row = square().floating_with(shown, copy, move |options| {
        options
            .boundary(FloatingBoundary::Window)
            .dismiss(FloatingDismiss {
                out_of_sight,
                ..FloatingDismiss::default()
            })
    });

    window(in_a_list(100.0, row))
}

#[test]
fn a_popover_closes_once_nothing_of_its_view_is_in_sight_and_can_be_opened_again() {
    let shown = State::new(false);
    let mut window = window(in_a_list(100.0, square().popover(shown.binding(), copy)));

    shown.set(true);
    frame(&mut window);
    scroll(&mut window, 139.0);
    assert!(item(&window).is_some(), "a point of its view is left");

    scroll(&mut window, 2.0);
    assert_eq!(item(&window), None);
    assert!(!shown.get(), "it closed as the user closes it");

    scroll(&mut window, -100.0);
    shown.set(true);
    frame(&mut window);
    assert!(item(&window).is_some());
}

#[test]
fn a_popover_closes_when_its_view_is_hidden_and_does_not_come_back_with_it() {
    let (shown, there) = (State::new(true), State::new(true));
    let row = when(move || there.get(), square().popover(shown.binding(), copy));
    let mut window = window(in_a_list(100.0, row));

    assert!(item(&window).is_some());
    there.set(false);
    frame(&mut window);
    frame(&mut window);
    assert_eq!((item(&window), shown.get()), (None, false));

    there.set(true);
    frame(&mut window);
    assert_eq!(item(&window), None);
}

#[test]
fn what_floats_can_stay_when_its_view_goes_out_of_sight() {
    for (closes, stays) in [(true, false), (false, true)] {
        let shown = State::new(true);
        let mut window = with_a_popover(shown, closes);

        assert!(item(&window).is_some());
        scroll(&mut window, 200.0);
        assert_eq!((item(&window).is_some(), shown.get()), (stays, stays));
    }
}

#[test]
fn a_popover_and_a_menu_close_by_what_they_say_and_leave_the_window_usable_when_a_press_does_not() {
    let nothing = FloatingDismiss::NEVER;

    for (dismiss, press_closes, escape_closes) in [
        (FloatingDismiss::default(), true, true),
        (nothing, false, false),
        (nothing.outside_click(true), true, false),
        (nothing.escape(true), false, true),
    ] {
        for is_menu in [false, true] {
            let shown = State::new(true);
            let presses = State::new(0);
            let view = small_square();
            let view = if is_menu {
                view.menu_with(shown, copy, move |options| options.dismiss(dismiss))
            } else {
                view.popover_with(shown, copy, move |options| options.dismiss(dismiss))
            };
            let mut window = window(
                VStack::new()
                    .spacing(0.0)
                    .child(small_square().on_click(move |_| presses.set(presses.peek() + 1)))
                    .child(view)
                    .frame(400.0, 300.0),
            );
            let says = format!("{dismiss:?}, menu: {is_menu}");

            assert!(item(&window).is_some(), "{says}");
            window.press(Key::Escape);
            frame(&mut window);
            assert_eq!(shown.get(), !escape_closes, "{says}");

            shown.set(true);
            frame(&mut window);
            window.click(200.0, 140.0);
            frame(&mut window);
            assert_eq!(shown.get(), !press_closes, "{says}");
            assert_eq!(presses.get(), i32::from(!press_closes), "{says}");
        }
    }
}

#[test]
fn a_press_outside_closes_a_submenu_and_not_the_menu_that_stays_open_on_it() {
    for (dismiss, stays) in [
        (FloatingDismiss::NEVER, true),
        (FloatingDismiss::default(), false),
    ] {
        let shown = State::new(true);
        let mut window = window(
            small_square()
                .menu_with(
                    shown,
                    || Submenu::new("More", copy).into_view(),
                    move |options| options.dismiss(dismiss),
                )
                .frame(400.0, 300.0),
        );

        // Onto the row, and into its menu.
        for key in [Key::Down, Key::Right] {
            window.press(key);
            frame(&mut window);
        }

        assert_eq!(items(&window).len(), 2);

        window.click(10.0, 10.0);
        frame(&mut window);
        assert_eq!(items(&window).len(), usize::from(stays));
        assert_eq!(shown.get(), stays);
    }
}

#[test]
fn a_popover_stays_while_its_view_is_drawn_outside_of_what_is_pressed_around_it() {
    let stays = |clips: bool| {
        let (shown, down) = (State::new(true), State::new(0.0));
        let view = square()
            .popover(shown.binding(), copy)
            .offset(0.0, move || down.get())
            .frame(100.0, 40.0);
        let view = if clips {
            view.clip_shape(Rectangle)
        } else {
            view.content_shape(Rectangle)
        };
        let mut window = window(view.frame(400.0, 300.0));

        assert!(item(&window).is_some());
        down.set(60.0);
        frame(&mut window);

        item(&window).is_some()
    };

    assert!(stays(false));
    assert!(!stays(true), "nothing is drawn out there");
}

#[test]
fn a_dialog_stays_when_the_view_that_asked_for_it_is_scrolled_away() {
    let (shown, far) = (State::new(false), State::new(false));
    let list = VStack::new()
        .spacing(0.0)
        .child(If::new(move || far.get(), square().frame(400.0, 900.0)))
        .child(square().frame(400.0, 40.0).sheet(shown, copy));
    let mut window = window(ScrollView::new(list));

    shown.set(true);
    frame(&mut window);
    assert!(item(&window).is_some());

    far.set(true);
    frame(&mut window);
    assert!(item(&window).is_some());
}

#[test]
fn a_menu_that_the_user_opens_again_after_it_closed_out_of_sight_is_there() {
    let mut window = window(in_a_list(100.0, square().context_menu(copy)));

    right_click(&mut window, 60.0, 120.0);
    scroll(&mut window, 130.0);
    assert_eq!(item(&window), None);

    scroll(&mut window, -130.0);
    assert_eq!(item(&window), None, "it does not come back by itself");

    right_click(&mut window, 60.0, 120.0);
    assert!(item(&window).is_some());
}

#[test]
fn a_menu_from_the_keyboard_is_there_for_as_long_as_any_of_its_view_is_in_sight() {
    // The corner that the menu is below is 20 points under the bottom of the window.
    let row = square().focusable(true).context_menu(copy);
    let mut window = window(in_a_list(280.0, row));
    let focused = window.focus.order(window.root)[0];

    window.focus.focus(Some(focused), false, false);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Menu));
    frame(&mut window);
    assert!(item(&window).is_some());

    // The corner goes past the top, by less than the view.
    scroll(&mut window, 319.0);
    assert!(item(&window).is_some());

    scroll(&mut window, 2.0);
    assert_eq!(item(&window), None);
}

#[test]
fn a_menu_from_the_keyboard_opens_for_a_view_that_is_out_of_sight_and_stays_until_it_was_seen() {
    let row = square().focusable(true).context_menu(copy);
    let mut window = window(in_a_list(100.0, row));
    let focused = window.focus.order(window.root)[0];

    scroll(&mut window, 500.0);
    window.focus.focus(Some(focused), false, false);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Menu));
    frame(&mut window);
    assert!(item(&window).is_some());

    scroll(&mut window, -400.0);
    assert!(item(&window).is_some());

    scroll(&mut window, 400.0);
    assert_eq!(item(&window), None);
}

#[test]
fn a_menu_closes_when_the_list_that_it_was_opened_on_is_gone_from_its_view() {
    let shown = State::new(true);
    let content = ZStack::new()
        .child(square())
        .child(If::new(move || shown.get(), in_a_list(100.0, square())));
    let mut window = window(content.context_menu(copy));

    right_click(&mut window, 60.0, 120.0);
    assert!(item(&window).is_some());

    shown.set(false);
    frame(&mut window);
    assert_eq!(item(&window), None);
}

#[test]
fn a_view_that_moves_what_is_in_it_by_itself_says_where_the_menu_goes() {
    let place = State::new(Some(Point::default()));
    let asked = State::new(None);
    let mut window = window(
        square()
            .frame(400.0, 300.0)
            .context_menu_with(copy, move |options| {
                options.follow(move |at| {
                    asked.set(Some(at));
                    place.set(Some(at));

                    move || place.peek()
                })
            }),
    );

    right_click(&mut window, 60.0, 120.0);
    assert_eq!(asked.peek(), Some(Point::new(60.0, 120.0)));

    let opened = item(&window).expect("the menu is open");

    place.set(Some(Point::new(100.0, 80.0)));
    frame(&mut window);

    let moved = item(&window).expect("it is still open");

    assert_eq!((moved.x, moved.y), (opened.x + 40.0, opened.y - 40.0));

    // Past the edge of the view it is out of sight, whether or not it is gone.
    place.set(Some(Point::new(100.0, -1.0)));
    frame(&mut window);
    assert_eq!(item(&window), None);

    right_click(&mut window, 60.0, 120.0);
    assert!(item(&window).is_some());

    place.set(None);
    frame(&mut window);
    assert_eq!(item(&window), None, "what it was opened on is gone");
}
