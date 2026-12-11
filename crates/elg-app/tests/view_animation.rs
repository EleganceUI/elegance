//! A layout that an animated change causes moves what it moves over time, in the frames of the
//! app's loop.

mod common;

use common::*;
use elg_animation::{Animation, with_animation};
use elg_app::{
    Built, FrameRequest, InputEvent, ViewContent, WindowContent, WindowDesc, WindowHandle,
};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Event;
use elg_reactive::State;
use elg_render::display::{Command, Scene};
use elg_ui::{ForEach, IntoView, Rectangle, ShapeExt, VStack, ViewExt};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

type OnBuild = Box<dyn FnMut(usize)>;

/// A view's content that notes each scene and lets the test act as frames are built.
struct Spy {
    inner: ViewContent,
    scenes: Rc<RefCell<Vec<Scene>>>,
    on_build: OnBuild,
}

impl WindowContent for Spy {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let built = self.inner.build(request);

        self.scenes.borrow_mut().push(built.scene.clone());

        let number = self.scenes.borrow().len();

        (self.on_build)(number);

        built
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        self.inner.input(window, event)
    }

    fn update(&mut self, window: &WindowHandle) -> bool {
        self.inner.update(window)
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }
}

fn color_of(item: i32) -> Color {
    Color::hex(0x10 * item as u32)
}

/// Where the rectangle with the colour of `item` is drawn, from the top of the scene.
fn y_of(scene: &Scene, item: i32) -> Option<f32> {
    scene.commands.iter().find_map(|command| match command {
        Command::Rect(rect) if rect.fill == ShapeStyle::Color(color_of(item)) => Some(rect.rect.y),
        _ => None,
    })
}

#[test]
fn what_an_animated_change_moves_is_drawn_on_its_way_in_the_frames_after_it() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let items = State::new(vec![1, 2, 3]);
    let change = items;
    let send = h.control.sender();

    // A frame that is not made ends the run from outside, to fail and not to hang.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    h.app.window(
        WindowDesc::new("layout").size(60, 80),
        Spy {
            inner: ViewContent::new(
                VStack::new()
                    .spacing(0.0)
                    .child(ForEach::new(
                        items,
                        |item| *item,
                        |item| Rectangle.fill(color_of(*item)).frame(20.0, 20.0),
                    ))
                    .into_view(),
            ),
            scenes: scenes.clone(),
            on_build: Box::new(move |number| match number {
                1 => with_animation(&Animation::linear(30.0), || change.set(vec![2, 3])),
                4 => handle.quit(),
                _ => {}
            }),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    assert!(scenes.len() >= 4, "{} frames", scenes.len());

    // Three in a column, centred in 80: the third is at 50. Alone with the second it would be at
    // 40; a long animation has it still near 50 in the frames after the change, and not at once.
    assert_eq!(y_of(&scenes[0], 3), Some(50.0));

    let later = y_of(&scenes[2], 3).expect("it is drawn");

    assert!(later > 45.0 && later <= 50.0, "{later}");
}
