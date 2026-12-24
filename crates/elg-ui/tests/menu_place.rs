//! Where a menu is while what it was opened on moves: it goes with that.

mod common;

use common::{Window, square};
use elg_geometry::{Point, Rect};
use elg_platform::{Key, PointerButton};
use elg_ui::{
    ContextMenuExt, ElementId, EventExt, IntoView, KeyEvent, KeyKind, MenuItem, PointerKind,
    ScrollEvent, ScrollView, VStack, View, ViewExt, window_layer,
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

/// Scrolls by 30 points, which the menu that is open goes along with.
fn moves_along(window: &mut Window) {
    let opened = item(window).expect("the menu is open");

    scroll(window, 30.0);

    let moved = item(window).expect("it is still open");

    assert_eq!((moved.x, moved.y), (opened.x, opened.y - 30.0));
}

#[test]
fn a_menu_at_the_pointer_moves_with_the_row_it_was_opened_on() {
    let mut window = window(in_a_list(100.0, square().context_menu(copy)));

    right_click(&mut window, 60.0, 120.0);
    moves_along(&mut window);
}

#[test]
fn a_menu_of_a_scroll_view_moves_with_what_is_scrolled_in_it() {
    let mut window = window(in_a_list(100.0, square()).context_menu(copy));

    scroll(&mut window, 10.0);
    right_click(&mut window, 60.0, 120.0);
    moves_along(&mut window);
}

#[test]
fn a_menu_from_the_keyboard_moves_with_its_view() {
    let row = square().focusable(true).context_menu(copy);
    let mut window = window(in_a_list(100.0, row));
    let focused = window.focus.order(window.root)[0];

    window.focus.focus(Some(focused), false, false);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Menu));
    frame(&mut window);
    moves_along(&mut window);
}
