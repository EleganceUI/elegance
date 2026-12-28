//! A view that is there while a condition holds.

mod common;

use common::{Window, square};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{EventExt, HStack, IntoView, LayoutExt, when};
use std::cell::Cell;
use std::rc::Rc;

fn rects(window: &Window) -> usize {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .filter(|command| matches!(command, Command::Rect(_)))
        .count()
}

#[test]
fn a_view_takes_room_draws_and_is_hit_only_while_it_is_shown() {
    let shown = State::new(false);
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let mut window = Window::fill(
        HStack::new()
            .spacing(0.0)
            .child(square().frame(20.0, 20.0))
            .child(when(
                shown,
                square()
                    .frame(30.0, 20.0)
                    .on_click(move |_| counted.set(counted.get() + 1)),
            ))
            .into_view(),
    );
    let width = |window: &Window| window.tree.frame(window.root).unwrap().width;

    assert_eq!(width(&window), 20.0);
    assert_eq!(rects(&window), 1);

    window.click(30.0, 10.0);
    assert_eq!(clicks.get(), 0);

    shown.set(true);
    window.frame();
    window.relayout();

    assert_eq!(width(&window), 50.0);
    assert_eq!(rects(&window), 2);

    window.click(30.0, 10.0);
    assert_eq!(clicks.get(), 1);

    shown.set(false);
    window.frame();
    window.relayout();

    assert_eq!(width(&window), 20.0);
    window.click(30.0, 10.0);
    assert_eq!(clicks.get(), 1);
}
