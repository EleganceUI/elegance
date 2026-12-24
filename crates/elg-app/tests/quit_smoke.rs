//! An app that macOS ends, as by Quit in the Dock: AppKit is told to terminate the program, asks the app first, and
//! the app that says no goes on until it agrees.
//!
//! One program, as winit makes one event loop to a process and wants it on the main thread.

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("quit_smoke: only macOS asks, skipping");
}

#[cfg(target_os = "macos")]
fn main() {
    if !elg_platform::system_has_display() {
        println!("quit_smoke: no display, skipping");

        return;
    }

    match smoke::run() {
        Ok(()) => println!("quit_smoke: ok"),
        Err(message) => {
            eprintln!("quit_smoke: {message}");
            std::process::exit(1);
        }
    }
}

#[cfg(target_os = "macos")]
mod smoke {
    use elg_app::{App, Built, CloseAnswer, CloseRequest, FrameRequest, WindowContent, WindowDesc};
    use elg_core::ErrorKind;
    use elg_paint::Color;
    use elg_reactive::after;
    use elg_render::display::Scene;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// A window with nothing in it, which does something as it is shown first.
    struct Blank(Option<Box<dyn FnOnce()>>);

    impl WindowContent for Blank {
        fn build(&mut self, request: &FrameRequest) -> Built {
            if let Some(first) = self.0.take() {
                first();
            }

            Built {
                scene: Scene {
                    size: request.size,
                    scale: request.scale,
                    background: Color::new(0.1, 0.1, 0.1, 1.0),
                    commands: Vec::new(),
                },
                animating: false,
            }
        }
    }

    pub fn run() -> Result<(), String> {
        let app = App::new();
        let asked: Rc<RefCell<Vec<CloseRequest>>> = Rc::default();
        let went_on = Rc::new(Cell::new(false));
        let (log, heard, later) = (asked.clone(), asked.clone(), went_on.clone());

        app.on_close_request(move |request| {
            log.borrow_mut().push(request.clone());

            CloseAnswer::Stay
        });
        app.window(
            WindowDesc::new("Elegance quit smoke").size(120, 80),
            Blank(Some(Box::new(move || {
                after(0.3, elg_platform::windowing::synthetic::terminate_app);
                after(0.9, move || {
                    later.set(true);

                    if let Some(request) = heard.borrow().first() {
                        request.proceed();
                    }
                });
            }))),
        );

        // An app that is never asked would run for ever.
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(30));
            eprintln!("quit_smoke: the app did not end");
            std::process::exit(1);
        });

        match app.run() {
            Ok(_) => {}
            Err(error)
                if error.kind() == ErrorKind::Gpu
                    && std::env::var_os("ELG_GPU_REQUIRED").is_none() =>
            {
                println!("quit_smoke: no adapter that can present, skipping: {error}");

                return Ok(());
            }
            Err(error) => return Err(format!("the run failed: {error}")),
        }

        if !went_on.get() {
            return Err("the app did not go on after it said no".into());
        }

        match asked.borrow().as_slice() {
            [request] if request.window().is_none() && request.ends_app() => Ok(()),
            other => Err(format!("the app was asked {other:?}")),
        }
    }
}
