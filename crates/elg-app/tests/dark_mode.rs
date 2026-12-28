//! The colour scheme of the system: a window is drawn in it, and drawn again when it changes.

mod common;

use common::*;
use elg_app::{Built, FrameRequest, ViewContent, WindowContent, WindowDesc};
use elg_paint::Color;
use elg_render::display::Scene;
use elg_ui::{EnvironmentValues, IntoView, LayoutExt, Rectangle, ShapeExt, ThemeColor};
use std::cell::RefCell;
use std::rc::Rc;

fn desc() -> WindowDesc {
    WindowDesc::new("dark").size(60, 40)
}

/// A view's content that notes what it was asked and each scene it made.
struct Spy {
    inner: ViewContent,
    asked: Rc<RefCell<Vec<Option<bool>>>>,
    scenes: Rc<RefCell<Vec<Scene>>>,
    on_build: Box<dyn FnMut(usize)>,
}

impl WindowContent for Spy {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let built = self.inner.build(request);

        self.asked.borrow_mut().push(request.dark_mode);
        self.scenes.borrow_mut().push(built.scene.clone());

        let number = self.scenes.borrow().len();

        (self.on_build)(number);

        built
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }
}

/// The background of the theme in a scheme.
fn background(scheme: elg_ui::ColorScheme) -> Color {
    let mut environment = EnvironmentValues::new();

    environment.set::<elg_ui::ColorSchemeKey>(scheme);

    environment.color(ThemeColor::Background)
}

#[test]
fn a_window_is_drawn_in_the_scheme_of_the_system_and_again_when_it_changes() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let asked = Rc::new(RefCell::new(Vec::new()));
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let log = h.control.clone();

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(
                Rectangle
                    .fill(ThemeColor::Background)
                    .into_view()
                    .frame(10.0, 10.0),
            ),
            asked: asked.clone(),
            scenes: scenes.clone(),
            on_build: Box::new(move |number| {
                let window = log.created.borrow()[0].0;

                match number {
                    // The system turns light after the first frame.
                    1 => control.set_dark_mode(window, false),
                    _ => handle.quit(),
                }
            }),
        },
    );

    // The system is dark when the window is made.
    h.control.initial_dark_mode.set(Some(true));
    h.run().expect("the run ends well");

    let asked = asked.borrow();
    let scenes = scenes.borrow();

    // Dark at first, light after the change (a frame may follow while the run ends).
    assert_eq!(asked[..2], [Some(true), Some(false)]);
    assert_eq!(scenes[0].background, background(elg_ui::ColorScheme::Dark));
    assert_eq!(scenes[1].background, background(elg_ui::ColorScheme::Light));
    assert_ne!(scenes[0].background, scenes[1].background);
}
