//! Tooltips: a hint near a view while the pointer rests on it.

mod common;

use common::{Clock, Window, square};
use elg_geometry::Point;
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    Button, EventExt, FloatingBoundary, ForEach, IntoView, LayoutExt, OverlayExt, Text, TextExt,
    TooltipOptions, View, window_layer,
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

const LONG: &str = "Volumetric fog density";

/// `view` in the top left corner of a window, after the pointer has rested on it.
fn rested_on(view: impl IntoView) -> Window {
    let clock = Clock::start();
    let view = elg_ui::ZStack::new()
        .alignment(elg_geometry::Alignment::TOP_LEADING)
        .child(square().frame(400.0, 300.0))
        .child(view);
    let mut window = Window::sized(window_layer(view), 400.0, 300.0);

    // What is cut is known once it is drawn.
    window.tree.paint(window.root, 1.0);
    window.move_to(10.0, 8.0);
    clock.advance(0.7);
    window.events.tick();
    layout(&mut window);

    window
}

fn is_open(window: &Window) -> bool {
    window.tree.children(window.root).len() == 2
}

/// `LONG` in less room than it needs.
fn cut() -> View {
    Text::new(LONG).line_limit(1).frame(60.0, 16.0).into_view()
}

#[test]
fn text_that_was_cut_shows_all_of_itself() {
    let window = rested_on(cut());
    let same = rested_on(square().frame(60.0, 16.0).tooltip(LONG));

    assert!(is_open(&window));

    let (own, same) = (window.floats_at(), same.floats_at());

    assert!(own.width > 60.0 && own.y >= 16.0);
    assert!(near(own.width, same.width) && near(own.height, same.height));
}

#[test]
fn the_limit_of_the_environment_does_not_cut_the_tooltip_too() {
    let long = "a word and another ".repeat(8);
    let limited = Text::new(long).frame(60.0, 16.0).line_limit(1);
    let window = rested_on(limited);

    // It wraps, in several lines.
    assert!(window.floats_at().width <= 420.0);
    assert!(window.floats_at().height > 40.0);
}

#[test]
fn text_that_is_all_there_has_no_tooltip() {
    assert!(!is_open(&rested_on(
        Text::new(LONG).line_limit(1).frame(300.0, 16.0)
    )));
}

#[test]
fn a_view_can_keep_its_text_from_showing_all_of_itself() {
    assert!(!is_open(&rested_on(cut().truncation_tooltip(false))));
}

#[test]
fn text_that_was_cut_leaves_it_at_the_tooltip_around_it() {
    let around = |enabled: bool| {
        cut().tooltip_view(
            || square().frame(80.0, 40.0).into_view(),
            move |options| options.enabled(enabled),
        )
    };
    let window = rested_on(around(true));

    assert!(is_open(&window), "one, and not both");
    assert!(near(window.floats_at().height, 52.0) || near(window.floats_at().height, 50.0));

    // One that does not show is as none.
    let window = rested_on(around(false));

    assert!(is_open(&window));
    assert!(window.floats_at().height < 40.0);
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

#[test]
fn the_tooltip_of_cut_text_goes_along_with_the_text() {
    let (says, there) = (State::new(LONG.to_owned()), State::new(vec![1]));
    let text = move |_: &i32| Text::new(says).line_limit(1).frame(60.0, 16.0);
    let mut window = rested_on(ForEach::new(there, |id| *id, text));
    let before = window.floats_at().width;

    says.set(format!("{LONG} and more"));
    layout(&mut window);

    assert!(window.floats_at().width > before);

    there.set(Vec::new());
    layout(&mut window);

    assert!(!is_open(&window));
}

#[test]
fn a_press_goes_through_cut_text_as_through_any_other() {
    let pressed = Rc::new(Cell::new(0));
    let counted = pressed.clone();
    let mut window = rested_on(cut().on_click(move |_| counted.set(counted.get() + 1)));

    assert!(is_open(&window));

    window.click(10.0, 8.0);
    layout(&mut window);

    assert_eq!(pressed.get(), 1);
    assert!(!is_open(&window), "the press hides the tooltip");
}

#[test]
fn a_title_that_was_cut_still_moves_the_window() {
    let window = rested_on(cut().window_drag_area(true));
    let at = Point::new(10.0, 8.0);

    assert!(is_open(&window));
    assert!(window.events.drags_window_at(at));
    assert!(window.events.drag_areas().iter().any(|area| {
        (area.x..area.x + area.width).contains(&at.x)
            && (area.y..area.y + area.height).contains(&at.y)
    }));
}
