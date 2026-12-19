//! A panic that the error handler ends the run with comes out of `App::run` on a desktop, where the loop of the
//! window system runs the app: the panic is caught in the callback that runs the turn and raised again once the
//! loop has ended, with the windows taken down in order while it was there.
//!
//! One program, as winit makes one event loop to a process. With no display, or no adapter that can present,
//! it says so and ends well; run it with `ELG_GPU_SOFTWARE=1` under a virtual X server.

use elg_app::{App, ViewContent, WindowDesc};
use elg_core::{ErrorAction, ErrorKind};
use elg_ui::{IntoView, ViewExt, canvas};
use std::time::Duration;

fn main() {
    let has_display =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();

    if !has_display {
        println!("run_panic: no display, skipping");

        return;
    }

    // A loop that never ends would wait for ever: this ends it.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
        eprintln!("run_panic: the run did not end");
        std::process::exit(1);
    });

    let app = App::new();

    app.on_error(|_| ErrorAction::Quit);
    app.window(
        WindowDesc::new("Elegance run panic").size(200, 120),
        ViewContent::new(
            canvas(|_| panic!("the content panics"))
                .frame(80.0, 40.0)
                .into_view(),
        ),
    );

    let raised = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.run()));

    match raised {
        Err(payload) if payload.downcast_ref::<&str>() == Some(&"the content panics") => {
            println!("run_panic: ok");
        }
        Err(_) => fail("a panic came out, but not the one of the content"),
        Ok(Err(error))
            if error.kind() == ErrorKind::Gpu && std::env::var_os("ELG_GPU_REQUIRED").is_none() =>
        {
            println!("run_panic: no adapter that can present, skipping: {error}");
        }
        Ok(Err(error)) => fail(&format!("the run returned an error: {error}")),
        Ok(Ok(_)) => fail("the run ended well; the panic was lost"),
    }
}

fn fail(why: &str) -> ! {
    eprintln!("run_panic: {why}");
    std::process::exit(1);
}
