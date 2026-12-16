//! The title of a window: what the app sets after the window is made reaches the platform (the title bar,
//! and on the web the tab of the page).

mod common;

use common::*;
use elg_app::{Built, FrameRequest, WindowContent, WindowDesc};
use elg_paint::Color;
use elg_render::display::Scene;

struct Retitling {
    frames: usize,
}

impl WindowContent for Retitling {
    fn build(&mut self, request: &FrameRequest) -> Built {
        self.frames += 1;

        if self.frames == 1 {
            request.window.set_title("A new title");
        } else {
            request.window.set_title("Another title");
        }

        if self.frames == 3 {
            request.window.close();
        }

        Built {
            scene: Scene {
                size: request.size,
                scale: request.scale,
                background: Color::CLEAR,
                commands: Vec::new(),
            },
            animating: self.frames < 3,
        }
    }
}

#[test]
fn a_title_that_the_app_sets_reaches_the_window_once_each_time() {
    let _one = one_at_a_time();
    let mut h = Harness::new();

    h.app.window(
        WindowDesc::new("First").size(40, 30),
        Retitling { frames: 0 },
    );
    h.run().expect("the run ends well");

    let window = h.control.created.borrow()[0].0;
    let titles = h.control.log(window).titles.borrow().clone();

    assert_eq!(h.control.created.borrow()[0].1, "First");
    assert_eq!(titles.first().map(String::as_str), Some("A new title"));
    assert!(titles.contains(&"Another title".to_owned()), "{titles:?}");
}
