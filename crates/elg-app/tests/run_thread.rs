//! `App::run` off the main thread refuses with a usage error, and does not panic.
//!
//! It is a program of its own, as winit lets a process have one event loop and counts a refused try
//! as the one. With no display it says so and ends well.

use elg_app::{App, Built, FrameRequest, WindowContent, WindowDesc};
use elg_core::ErrorKind;
use elg_paint::Color;
use elg_render::display::Scene;

struct Empty;

impl WindowContent for Empty {
    fn build(&mut self, request: &FrameRequest) -> Built {
        Built {
            scene: Scene {
                size: request.size,
                scale: request.scale,
                background: Color::CLEAR,
                commands: Vec::new(),
            },
            animating: false,
        }
    }
}

fn main() {
    let has_display =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();

    if !has_display {
        println!("run_thread: no display, skipping");

        return;
    }

    let refused = std::thread::spawn(|| {
        let app = App::new();

        app.window(WindowDesc::new("never"), Empty);

        app.run().err().map(|error| error.kind())
    })
    .join();

    match refused {
        Ok(Some(ErrorKind::Usage)) => println!("run_thread: ok"),
        other => {
            eprintln!("run_thread: off the main thread the run gave {other:?}");
            std::process::exit(1);
        }
    }
}
