//! Floating content kept inside a container: a view marked `floating_container`.

mod common;

use common::{Window, square};
use elg_geometry::{Alignment, Rect};
use elg_platform::Key;
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    EffectsExt, EventExt, FloatingBoundary, FloatingContainerExt, FloatingEdge, FloatingExt,
    FloatingOptions, FloatingPlacement, HStack, IntoView, KeyEvent, KeyKind, View, ViewExt, ZStack,
    window_layer,
};
use std::cell::Cell;
use std::rc::Rc;

fn layout(window: &mut Window) {
    window.frame();
    window.relayout();
    window.changed();
}

struct Scene {
    shown: State<bool>,
    container_clicks: Rc<Cell<u32>>,
    content_clicks: Rc<Cell<u32>>,
    sibling_clicks: Rc<Cell<u32>>,
}

impl Scene {
    fn new() -> Self {
        Self {
            shown: State::new(false),
            container_clicks: Rc::default(),
            content_clicks: Rc::default(),
            sibling_clicks: Rc::default(),
        }
    }

    /// The left half, 200 by 300, which may be the container; an anchor of 50 by 20 in it, drawn
    /// at (140, 100), opens content of 80 by 40 beside it.
    fn left(&self, boundary: FloatingBoundary) -> View {
        let (container, content) = (self.container_clicks.clone(), self.content_clicks.clone());

        ZStack::new()
            .alignment(Alignment::TOP_LEADING)
            .child(
                square()
                    .frame(200.0, 300.0)
                    .on_click(move |_| container.set(container.get() + 1)),
            )
            .child(
                square()
                    .frame(50.0, 20.0)
                    .floating(
                        self.shown.binding(),
                        move || {
                            let content = content.clone();

                            square()
                                .frame(80.0, 40.0)
                                .on_click(move |_| content.set(content.get() + 1))
                        },
                        FloatingOptions {
                            placement: FloatingPlacement {
                                edge: FloatingEdge::Trailing,
                                ..FloatingPlacement::default()
                            },
                            boundary,
                            ..FloatingOptions::default()
                        },
                    )
                    .offset(140.0, 100.0),
            )
            .into_view()
    }

    fn window(&self, marked: bool) -> Window {
        let sibling = self.sibling_clicks.clone();
        let left = self.left(if marked {
            FloatingBoundary::Container
        } else {
            FloatingBoundary::Window
        });
        let left = if marked {
            left.floating_container()
        } else {
            left
        };

        Window::sized(
            window_layer(
                HStack::new().spacing(0.0).child(left).child(
                    square()
                        .frame(200.0, 300.0)
                        .on_click(move |_| sibling.set(sibling.get() + 1)),
                ),
            ),
            400.0,
            300.0,
        )
    }
}

#[test]
fn content_that_has_no_room_beside_its_view_is_kept_inside_the_container() {
    let scene = Scene::new();
    let mut window = scene.window(true);

    scene.shown.set(true);
    layout(&mut window);

    window.click(125.0, 110.0);

    assert_eq!(scene.content_clicks.get(), 1);
    assert!(scene.shown.get());
    assert_eq!(scene.sibling_clicks.get(), 0);
}

#[test]
fn a_press_outside_closes_it_and_goes_no_further_even_on_a_view_outside_the_container() {
    let scene = Scene::new();
    let mut window = scene.window(true);

    scene.shown.set(true);
    layout(&mut window);

    window.click(230.0, 110.0);
    layout(&mut window);

    assert!(!scene.shown.get());
    assert_eq!(scene.sibling_clicks.get(), 0);

    window.click(230.0, 110.0);

    assert_eq!(scene.sibling_clicks.get(), 1);
}

#[test]
fn without_a_container_the_window_is_the_boundary() {
    let scene = Scene::new();
    let mut window = scene.window(false);

    scene.shown.set(true);
    layout(&mut window);

    // The content is beside the view, past the half of the window that holds it.
    window.click(230.0, 110.0);

    assert_eq!(scene.content_clicks.get(), 1);
    assert_eq!(scene.sibling_clicks.get(), 0);
}

#[test]
fn a_press_in_the_container_outside_the_content_closes_it_and_escape_does_too() {
    let scene = Scene::new();
    let mut window = scene.window(true);

    scene.shown.set(true);
    layout(&mut window);
    window.click(20.0, 250.0);
    layout(&mut window);

    assert!(!scene.shown.get());
    assert_eq!(scene.container_clicks.get(), 0);

    scene.shown.set(true);
    layout(&mut window);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Escape));
    layout(&mut window);

    assert!(!scene.shown.get());

    // And what closed it is gone from the screen.
    window.click(125.0, 110.0);

    assert_eq!(scene.content_clicks.get(), 0);
    assert_eq!(scene.container_clicks.get(), 1);
}

#[test]
fn what_the_container_shows_is_cut_to_it() {
    let scene = Scene::new();
    let mut window = scene.window(true);

    scene.shown.set(true);
    layout(&mut window);

    let clips: Vec<Rect> = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Clip(clip) => Some(clip.rect),
            _ => None,
        })
        .collect();

    assert!(
        clips.contains(&Rect::new(0.0, 0.0, 200.0, 300.0)),
        "{clips:?}"
    );
}

#[test]
fn a_container_that_is_removed_takes_what_it_shows_and_the_window_forgets_it() {
    let scene = Scene::new();
    let present = State::new(true);
    let sibling = scene.sibling_clicks.clone();
    let left = scene.left(FloatingBoundary::Container).floating_container();
    let mut window = Window::sized(
        window_layer(
            HStack::new()
                .spacing(0.0)
                .child(elg_ui::If::new(present, left))
                .child(
                    square()
                        .frame(200.0, 300.0)
                        .on_click(move |_| sibling.set(sibling.get() + 1)),
                ),
        ),
        400.0,
        300.0,
    );

    scene.shown.set(true);
    layout(&mut window);

    present.set(false);
    layout(&mut window);
    layout(&mut window);

    // Nothing of the window's layer is waiting for a press outside it.
    window.click(100.0, 150.0);

    assert_eq!(scene.sibling_clicks.get(), 1);
    assert_eq!(scene.content_clicks.get(), 0);
}
