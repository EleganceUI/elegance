//! An app run through its real entry point, on the system's windows, on a virtual X server.
//!
//! One program, as winit makes one event loop to a process and wants it on the main thread. With no
//! display it says so and ends well. The adapter must be one that can present, which under a
//! virtual X server is the CPU one: run it with `ELG_GPU_SOFTWARE=1`.

use elg_app::{App, Built, FrameRequest, WindowContent, WindowDesc};
use elg_core::ErrorKind;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand, Scene};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn main() {
    let has_display =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();

    if !has_display {
        println!("run_smoke: no display, skipping");

        return;
    }

    match run() {
        Ok(()) => println!("run_smoke: ok"),
        Err(message) => {
            eprintln!("run_smoke: {message}");
            std::process::exit(1);
        }
    }
}

struct Content {
    frames: Rc<Cell<u32>>,
    presented: Rc<RefCell<Vec<bool>>>,
}

impl WindowContent for Content {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let number = self.frames.get() + 1;

        self.frames.set(number);

        if number == 1 {
            let presented = self.presented.clone();
            let window = request.window.clone();

            // The window closes when it has been told, which ends the app as it is the last.
            request.window.on_presented(move |was| {
                presented.borrow_mut().push(was);
                window.close();
            });
        }

        // Frames, each with something new to draw, until the callback is heard; a bound keeps a lost
        // answer from running for ever.
        if self.presented.borrow().is_empty() && number < 300 {
            request.window.request_frame();
        }

        let bar = Command::Rect(RectCommand {
            rect: Rect::new(4.0 + (number % 8) as f32 * 6.0, 4.0, 20.0, 20.0),
            radii: CornerRadii::all(4.0),
            fill: ShapeStyle::Color(Color::new(0.2, 0.5, 0.9, 1.0)),
            border: Color::CLEAR,
            border_width: 0.0,
        });

        Built {
            scene: Scene {
                size: request.size,
                scale: request.scale,
                background: Color::new(0.1, 0.1, 0.1, 1.0),
                commands: vec![bar],
            },
            animating: false,
        }
    }
}

fn run() -> Result<(), String> {
    let frames = Rc::new(Cell::new(0));
    let presented = Rc::new(RefCell::new(Vec::new()));
    let app = App::new();

    app.window(
        WindowDesc::new("Elegance run smoke").size(120, 80),
        Content {
            frames: frames.clone(),
            presented: presented.clone(),
        },
    );

    match app.run() {
        Ok(_) => {}
        Err(error)
            if error.kind() == ErrorKind::Gpu && std::env::var_os("ELG_GPU_REQUIRED").is_none() =>
        {
            println!("run_smoke: no adapter that can present, skipping: {error}");

            return Ok(());
        }
        Err(error) => return Err(format!("the run failed: {error}")),
    }

    // The callback asked in the first frame was called once, with true, before the run returned.
    if *presented.borrow() != vec![true] {
        return Err(format!("the callback heard {:?}", presented.borrow()));
    }

    println!("run_smoke: {} frames", frames.get());

    Ok(())
}
