//! An app that macOS ends, as by Quit in the Dock: AppKit is told to terminate the program, asks the app first, and
//! the app that says no goes on until it agrees. One that agrees at once is taken down in order, and then AppKit ends
//! the process from within `App::run`.
//!
//! One program, as winit makes one event loop to a process and wants it on the main thread. It runs itself once more
//! for the app that agrees at once, whose process is what ends.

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

    if std::env::args().any(|argument| argument == smoke::AGREES) {
        smoke::run_that_agrees();

        return;
    }

    match smoke::run().and_then(|()| smoke::agreeing_is_the_end_of_the_process()) {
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

    /// The argument of the process whose app lets macOS end it.
    pub const AGREES: &str = "--agrees";

    const TAKEN_DOWN: &str = "quit_smoke: what the window showed was taken down";
    const RETURNED: &str = "quit_smoke: the run returned";

    /// A window with nothing in it, which does something as it is shown first and may say when it goes.
    struct Blank {
        first: Option<Box<dyn FnOnce()>>,
        _told: Option<Told>,
    }

    /// Says that what it belongs to goes.
    struct Told;

    impl Drop for Told {
        fn drop(&mut self) {
            println!("{TAKEN_DOWN}");
        }
    }

    impl WindowContent for Blank {
        fn build(&mut self, request: &FrameRequest) -> Built {
            if let Some(first) = self.first.take() {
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
            Blank {
                first: Some(Box::new(move || {
                    after(0.3, elg_platform::windowing::synthetic::terminate_app);
                    after(0.9, move || {
                        later.set(true);

                        if let Some(request) = heard.borrow().first() {
                            request.proceed();
                        }
                    });
                })),
                _told: None,
            },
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

    /// Runs an app that lets macOS end it.
    pub fn run_that_agrees() {
        let app = App::new();

        app.on_close_request(|_| CloseAnswer::Proceed);
        app.window(
            WindowDesc::new("Elegance quit smoke").size(120, 80),
            Blank {
                first: Some(Box::new(|| {
                    after(0.3, elg_platform::windowing::synthetic::terminate_app);
                })),
                _told: Some(Told),
            },
        );

        match app.run() {
            Ok(_) => println!("{RETURNED}"),
            Err(error) => println!("quit_smoke: the run failed: {error}"),
        }
    }

    /// What the documentation of `App::on_close_request` says of an app that agrees when macOS ends it.
    pub fn agreeing_is_the_end_of_the_process() -> Result<(), String> {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        let ended = std::process::Command::new(program)
            .arg(AGREES)
            .output()
            .map_err(|error| error.to_string())?;
        let said = String::from_utf8_lossy(&ended.stdout);

        if !ended.status.success() {
            return Err(format!("the process ended with {}: {said}", ended.status));
        }

        if !said.contains(TAKEN_DOWN) {
            return Err(format!("the app was not taken down: {said:?}"));
        }

        if said.contains(RETURNED) {
            return Err("the run returned, which AppKit leaves no time for".into());
        }

        Ok(())
    }
}
