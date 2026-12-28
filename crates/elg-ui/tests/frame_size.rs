//! `frame_size`: a fixed frame whose size follows state.

mod common;

use common::Window;
use elg_geometry::{Alignment, Rect, Size};
use elg_reactive::State;
use elg_ui::{LayoutExt, Prop, Rectangle};

/// The frame and its content (a square of 10 by 10) after the effects ran and the layout was made.
fn laid_out(window: &mut Window) -> (Rect, Rect) {
    window.frame();
    window.relayout();

    let square = window.tree.children(window.root)[0];

    (
        window.tree.frame(window.root).unwrap(),
        window.tree.frame(square).unwrap(),
    )
}

fn window(size: State<Size>, alignment: Alignment) -> Window {
    let view = Rectangle
        .frame(10.0, 10.0)
        .frame_size(Prop::from_fn(move || size.get()), alignment);

    Window::sized(view, 300.0, 300.0)
}

#[test]
fn a_frame_of_a_size_that_follows_state_is_laid_out_again_when_it_changes() {
    let size = State::new(Size::new(100.0, 40.0));
    let mut window = window(size, Alignment::TOP_LEADING);
    let (frame, square) = laid_out(&mut window);

    assert_eq!((frame.width, frame.height), (100.0, 40.0));
    assert_eq!((square.x, square.y), (frame.x, frame.y), "at the alignment");

    size.set(Size::new(60.0, 80.0));

    let (frame, square) = laid_out(&mut window);

    assert_eq!((frame.width, frame.height), (60.0, 80.0));
    assert_eq!((square.x, square.y), (frame.x, frame.y));
}

#[test]
fn a_size_that_is_not_a_length_is_nothing() {
    let size = State::new(Size::new(f32::NAN, -5.0));
    let mut window = window(size, Alignment::CENTER);
    let (frame, _) = laid_out(&mut window);

    assert_eq!((frame.width, frame.height), (0.0, 0.0));
}
