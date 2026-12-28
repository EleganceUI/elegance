//! A tooltip in a window of its own (on a virtual X server, or the screen of macOS or Windows): it shows when the
//! pointer rests on its view, and the pointer goes through it, so that what is under the pointer is still the window of
//! the app where the tooltip overlaps the view.
//!
//! One program, as winit makes one event loop to a process and wants it on the main thread. With no display, a
//! window system that shows a program no windows of other programs or makes no input (a Wayland session shows and
//! takes nothing) it says so and ends well. The pointer and the count of the windows are Elegance's own
//! (`SyntheticInput` and `ScreenView`). Run it with `ELG_GPU_SOFTWARE=1`.

use elg_app::{App, ViewContent, WindowDesc};
use elg_core::ErrorKind;
use elg_paint::Color;
use elg_platform::windowing::synthetic::{ScreenView, SyntheticInput};
use elg_ui::{IntoView, LayoutExt, OverlayExt, Rectangle, ShapeExt};
use std::time::{Duration, Instant};

const TITLE: &str = "Elegance tooltip smoke";

fn main() {
    if !elg_platform::system_has_display() {
        println!("tooltip_smoke: no display, skipping");

        return;
    }

    // The connections are made here, where a system that has none is told to skip, and kept for the thread: an X
    // server that has its last client go resets, and refuses the next for a moment.
    let screen = match ScreenView::new() {
        Ok(screen) => screen,
        Err(error) => {
            println!("tooltip_smoke: popups are not windows of their own here, skipping: {error}");

            return;
        }
    };
    let input = match SyntheticInput::new() {
        Ok(input) => input,
        Err(error) => return skip(&format!("no way to make input: {error}")),
    };

    match run(screen, input) {
        Ok(()) => println!("tooltip_smoke: ok"),
        Err(message) => {
            eprintln!("tooltip_smoke: {message}");
            std::process::exit(1);
        }
    }
}

/// Ends well, or fails where input is required (`ELG_INPUT_REQUIRED`, which a run that has an X server sets).
fn skip(why: &str) {
    if std::env::var("ELG_INPUT_REQUIRED").is_ok_and(|v| !v.is_empty()) {
        eprintln!("tooltip_smoke: {why}");
        std::process::exit(1);
    }

    println!("tooltip_smoke: {why}, skipping");
}

fn drive(screen: &ScreenView, input: &SyntheticInput) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut found = None;

    while Instant::now() < deadline {
        if let Ok(Some(id)) = screen.find_by_title(TITLE) {
            found = Some(id);

            break;
        }

        std::thread::sleep(Duration::from_millis(100));
    }

    let Some(id) = found else {
        return Err("the window was not found".into());
    };

    std::thread::sleep(Duration::from_millis(800));

    let count = || {
        screen
            .windows_on_screen()
            .map_err(|error| error.to_string())
    };
    let before = count()?;
    let (x, y) = screen.origin_of(id).map_err(|error| error.to_string())?;

    // On the lower edge of the view, which is 40 high in the middle of 160: the tooltip is below it
    // and reaches a little over it, with the room around its panel.
    input
        .move_pointer_to(x + 120, y + 98)
        .map_err(|error| error.to_string())?;
    input
        .move_pointer_to(x + 121, y + 98)
        .map_err(|error| error.to_string())?;

    let mut seen;
    let shown = loop {
        // A look that fails here is one more look that finds nothing new: that the windows cannot be
        // counted at all was found by the count before.
        seen = count().unwrap_or(before);

        if seen > before {
            break true;
        }

        if Instant::now() > deadline {
            break false;
        }

        std::thread::sleep(Duration::from_millis(100));
    };

    if !shown {
        let under = screen.window_under_pointer().unwrap_or_default();

        return Err(format!(
            "the tooltip did not show: {before} windows before the pointer rested and {seen} after; the window under the pointer {under}; the window of the app {id} at {x}, {y}"
        ));
    }

    std::thread::sleep(Duration::from_millis(300));

    // What is under the pointer is the window of the app: the tooltip lets the pointer through.
    let under = screen
        .window_under_pointer()
        .map_err(|error| error.to_string())?;

    if count()? <= before {
        return Err("the tooltip went when the pointer moved a little".into());
    }

    if under != id {
        return Err(format!(
            "the window under the pointer is {under}, not {id}: {}",
            screen.describe_pointer()
        ));
    }

    Ok(())
}

fn run(screen: ScreenView, input: SyntheticInput) -> Result<(), String> {
    let view = Rectangle
        .fill(Color::hex(0xDDDDDD))
        .frame(100.0, 40.0)
        .tooltip_with("A short hint", |options| options.delay(0.0))
        .into_view();
    let app = App::new();
    let handle = app.handle();
    let driver = std::thread::spawn(move || {
        let result = drive(&screen, &input);

        handle.quit();

        result
    });

    app.window(
        WindowDesc::new(TITLE).size(240, 160),
        ViewContent::new(view),
    );

    match app.run() {
        Ok(_) => {}
        Err(error)
            if error.kind() == ErrorKind::Gpu && std::env::var_os("ELG_GPU_REQUIRED").is_none() =>
        {
            println!("tooltip_smoke: no adapter that can present, skipping: {error}");

            return Ok(());
        }
        Err(error) => return Err(format!("the run failed: {error}")),
    }

    driver
        .join()
        .map_err(|_| "the driver panicked".to_owned())??;

    Ok(())
}
