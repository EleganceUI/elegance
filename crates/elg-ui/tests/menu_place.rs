//! Where a menu is while what it was opened on moves: it goes with that, and closes once that is out of sight.

mod common;

use common::{Window, square};
use elg_geometry::{Point, Rect};
use elg_platform::{Key, PointerButton};
use elg_reactive::State;
use elg_ui::{
    ContextMenuExt, ElementId, EventExt, If, IntoView, KeyEvent, KeyKind, MenuButton, MenuItem,
    PointerKind, ScrollEvent, ScrollView, VStack, View, ViewExt, ZStack, window_layer,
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

/// Where the item of the menu that is open is.
fn item(window: &Window) -> Option<Rect> {
    fn within(window: &Window, id: ElementId) -> Option<Rect> {
        if window.tree.name(id) == Some("MenuItem") {
            return window.tree.frame(id);
        }

        window
            .tree
            .children(id)
            .into_iter()
            .find_map(|child| within(window, child))
    }

    within(window, window.root)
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
    let button = MenuButton::new("File", copy).into_view().frame(400.0, 40.0);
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
