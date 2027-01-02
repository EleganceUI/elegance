//! Tooltips: a hint near a view while the pointer rests on it.

mod common;

use common::{Clock, Window, square};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    Button, EventExt, FloatingBoundary, IntoView, LayoutExt, OverlayExt, TooltipOptions, View,
    window_layer,
};
use std::cell::Cell;
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn layout(window: &mut Window) {
    window.frame();
    window.relayout();
    window.changed();
}

fn options(delay: f64) -> TooltipOptions {
    TooltipOptions {
        boundary: FloatingBoundary::Window,
        delay,
        ..TooltipOptions::default()
    }
}

/// A black square of 50 by 20 with a tooltip of 80 by 40, in a window with a view of its own
/// behind it that counts the presses.
fn square_with_tooltip(delay: f64) -> (Window, Rc<Cell<u32>>, Rc<Cell<u32>>) {
    let (behind, built) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (counted, made) = (behind.clone(), built.clone());
    let view: View = elg_ui::ZStack::new()
        .alignment(elg_geometry::Alignment::TOP_LEADING)
        .child(
            square()
                .frame(400.0, 300.0)
                .on_click(move |_| counted.set(counted.get() + 1)),
        )
        .child(square().frame(50.0, 20.0).tooltip_view(
            move || {
                made.set(made.get() + 1);

                square().frame(80.0, 40.0).into_view()
            },
            move |_| options(delay),
        ))
        .into_view();

    (
        Window::sized(window_layer(view), 400.0, 300.0),
        behind,
        built,
    )
}

#[test]
fn a_tooltip_shows_when_the_pointer_has_rested_and_goes_when_it_leaves() {
    let clock = Clock::start();
    let (mut window, _, built) = square_with_tooltip(0.6);

    window.move_to(10.0, 10.0);
    window.events.tick();
    layout(&mut window);

    assert_eq!(built.get(), 0, "not yet");

    clock.advance(0.7);
    window.events.tick();
    layout(&mut window);

    assert_eq!(built.get(), 1);
    assert_eq!(
        window.tree.children(window.root).len(),
        2,
        "the panel is in the layer"
    );

    window.move_to(300.0, 200.0);
    window.events.tick();
    layout(&mut window);

    assert_eq!(window.tree.children(window.root).len(), 1);
}

#[test]
fn the_pointer_goes_through_a_tooltip_and_a_press_hides_it_for_good() {
    let (mut window, behind, built) = square_with_tooltip(0.0);

    window.move_to(10.0, 10.0);
    window.events.tick();
    layout(&mut window);

    assert_eq!(built.get(), 1);

    // On the tooltip, which is below the view at (0, 24), and nothing of the view.
    window.click(20.0, 30.0);
    layout(&mut window);

    assert_eq!(behind.get(), 1, "the press reached what is behind it");
    assert_eq!(window.tree.children(window.root).len(), 1, "and hid it");

    window.move_to(10.0, 10.0);
    window.move_to(300.0, 200.0);
    window.events.tick();
    layout(&mut window);

    assert_eq!(built.get(), 1, "it is not shown again");
}

#[test]
fn a_tooltip_is_a_panel_below_its_view_in_the_style_of_the_environment() {
    let mut window = Window::sized(
        window_layer(
            Button::new("Anchor", || {})
                .tooltip_with("A short hint", |_| options(0.0))
                .frame(240.0, 160.0),
        ),
        240.0,
        160.0,
    );

    window.move_to(120.0, 80.0);
    window.events.tick();
    layout(&mut window);

    let layer = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .find_map(|command| match command {
            Command::Layer(layer) => Some(*layer),
            _ => None,
        })
        .expect("the panel is a layer");

    assert!(near(layer.bounds.x, 79.15), "{:?}", layer.bounds);
    assert!(near(layer.bounds.y, 101.215));
    assert!(near(layer.bounds.width, 81.88));
    assert!(near(layer.bounds.height, 26.344));
    assert!(near(layer.shadow.expect("a shadow").radius, 6.0));

    // The surface, and the outline over the text; the panel does not clip.
    assert!(matches!(layer.children[0], Command::Rect(_)));
    assert!(matches!(layer.children.last(), Some(Command::Rect(_))));
}

/// A button with a tooltip, whose own handler takes the press.
fn button_with_tooltip(delay: f64) -> (Window, Rc<Cell<u32>>) {
    let built = Rc::new(Cell::new(0));
    let made = built.clone();
    let button = Button::new(square().frame(50.0, 20.0), || {}).tooltip_view(
        move || {
            made.set(made.get() + 1);

            square().frame(80.0, 40.0).into_view()
        },
        move |_| options(delay),
    );

    let view = elg_ui::ZStack::new()
        .alignment(elg_geometry::Alignment::TOP_LEADING)
        .child(square().frame(400.0, 300.0))
        .child(button);

    (Window::sized(window_layer(view), 400.0, 300.0), built)
}

#[test]
fn a_tooltip_that_waits_does_not_come_after_a_press() {
    let clock = Clock::start();
    let (mut window, built) = button_with_tooltip(0.6);

    window.click(10.0, 10.0);
    clock.advance(0.7);
    window.events.tick();
    layout(&mut window);

    assert_eq!(built.get(), 0, "the press ended the wait");

    // The pointer comes back, and rests.
    window.move_to(300.0, 200.0);
    window.events.tick();
    window.move_to(10.0, 10.0);
    clock.advance(0.7);
    window.events.tick();
    layout(&mut window);

    assert_eq!(built.get(), 1);
}

#[test]
fn a_press_hides_the_tooltip_of_a_view_that_takes_it() {
    let clock = Clock::start();
    let (mut window, built) = button_with_tooltip(0.6);

    window.move_to(10.0, 10.0);
    clock.advance(0.7);
    window.events.tick();
    layout(&mut window);

    assert_eq!(built.get(), 1);
    assert_eq!(window.tree.children(window.root).len(), 2);

    window.click(10.0, 10.0);
    layout(&mut window);

    assert_eq!(window.tree.children(window.root).len(), 1);
}

/// `view` in the top left corner of a window, after the pointer has rested on it.
fn rested_on(view: impl IntoView) -> Window {
    let clock = Clock::start();
    let view = elg_ui::ZStack::new()
        .alignment(elg_geometry::Alignment::TOP_LEADING)
        .child(square().frame(400.0, 300.0))
        .child(view);
    let mut window = Window::sized(window_layer(view), 400.0, 300.0);

    window.move_to(10.0, 8.0);
    clock.advance(0.7);
    window.events.tick();
    layout(&mut window);

    window
}

fn is_open(window: &Window) -> bool {
    window.tree.children(window.root).len() == 2
}

#[test]
fn a_tooltip_without_anything_to_say_does_not_show() {
    let says = State::new(String::new());
    let mut window = rested_on(square().frame(60.0, 16.0).tooltip(says));

    assert!(!is_open(&window));

    says.set("A hint".to_owned());
    layout(&mut window);

    assert!(is_open(&window), "the pointer is still there");
}
