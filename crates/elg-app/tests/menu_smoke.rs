//! A context menu in a window of its own on a virtual X server, chosen with a real pointer.
//!
//! Elegance's own `SyntheticInput` right-clicks near the right edge of the window, moves the pointer into the
//! menu, which reaches past the window of the app, and clicks its first item. That the item ran shows that the
//! menu is a window of the system, that it stayed open as the pointer went into it, and that a click in it
//! chooses the item.
//!
//! One program, as winit makes one event loop to a process and wants it on the main thread. With no display, a
//! window system that shows a program no windows of other programs or makes no input (popups are still panels in
//! the window on macOS and Windows, a gap with the C++ original, and a Wayland session shows and takes nothing) it
//! says so and ends well. Run it with `ELG_GPU_SOFTWARE=1`.

use elg_app::{App, ViewContent, WindowDesc};
use elg_core::ErrorKind;
use elg_paint::Color;
use elg_platform::PointerButton;
use elg_platform::windowing::synthetic::{ScreenView, SyntheticInput};
use elg_ui::{ContextMenuExt, IntoView, Menu, MenuItem, Rectangle, ShapeExt};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const TITLE: &str = "Elegance menu smoke";

fn main() {
    if !elg_platform::system_has_display() {
        println!("menu_smoke: no display, skipping");

        return;
    }

    // The windows of the screen are looked at, and input is made, from a thread of the test: that these can be
    // had at all is asked here, where a system that has none is told to skip. The connections are kept for the
    // thread: an X server that has its last client go resets, and refuses the next for a moment.
    let screen = match ScreenView::new() {
        Ok(screen) => screen,
        Err(error) => {
            println!("menu_smoke: popups are not windows of their own here, skipping: {error}");

            return;
        }
    };
    let input = match SyntheticInput::new() {
        Ok(input) => input,
        Err(error) => return skip(&format!("no way to make input: {error}")),
    };

    match run(screen, input) {
        Ok(()) => println!("menu_smoke: ok"),
        Err(message) => {
            eprintln!("menu_smoke: {message}");
            std::process::exit(1);
        }
    }
}

/// Ends well, or fails where input is required (`ELG_INPUT_REQUIRED`, which a run that has an X server sets).
fn skip(why: &str) {
    if std::env::var("ELG_INPUT_REQUIRED").is_ok_and(|v| !v.is_empty()) {
        eprintln!("menu_smoke: {why}");
        std::process::exit(1);
    }

    println!("menu_smoke: {why}, skipping");
}

fn click(input: &SyntheticInput, button: PointerButton) -> Result<(), String> {
    input
        .click(button, 1, Duration::ZERO)
        .map_err(|error| error.to_string())
}

/// What the real pointer does, from a thread of its own while the app runs.
fn drive(ran: &AtomicU32, screen: &ScreenView, input: &SyntheticInput) -> Result<(), String> {
    // The window is looked for for as long as a machine under load takes to start the app; what
    // the click does has a time of its own, from the click.
    let deadline = Instant::now() + Duration::from_secs(30);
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

    // Shown and drawn.
    std::thread::sleep(Duration::from_millis(1500));

    let (x, y) = screen.origin_of(id).map_err(|error| error.to_string())?;
    let (at_x, at_y) = (x + 230, y + 40);

    // The menu has its corner at the pointer, to the right of it where the display has room: its
    // first item is a little way in from there, outside the window of the app, which ends at 240.
    let (item_x, item_y) = (at_x + 30, at_y + 14);

    // The whole of it is tried again if it did not work: a machine under load may have lost the press
    // that opens the menu, which no click on the item makes up for. A press that finds the menu from
    // an attempt before it open closes it, and the next attempt opens it again.
    for _ in 0..5 {
        input
            .move_pointer_to(at_x, at_y)
            .map_err(|error| error.to_string())?;
        std::thread::sleep(Duration::from_millis(200));
        click(input, PointerButton::Right)?;
        std::thread::sleep(Duration::from_millis(1500));
        input
            .move_pointer_to(item_x, item_y)
            .map_err(|error| error.to_string())?;

        // The item is clicked until it is chosen: the menu may not be open yet, and a click that comes
        // before it lands outside the window of the app, which is nothing.
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(500));
            click(input, PointerButton::Left)?;
            std::thread::sleep(Duration::from_millis(500));

            if ran.load(Ordering::SeqCst) > 0 {
                return Ok(());
            }
        }
    }

    Err("the item was not chosen".into())
}

fn run(screen: ScreenView, input: SyntheticInput) -> Result<(), String> {
    let ran = Arc::new(AtomicU32::new(0));
    let counted = ran.clone();
    let view = Rectangle.fill(Color::hex(0xDDDDDD)).context_menu(move || {
        let counted = counted.clone();

        Menu::new()
            .child(MenuItem::new("Copy", move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }))
            .into_view()
    });
    let app = App::new();
    let handle = app.handle();
    let driving = ran.clone();
    let driver = std::thread::spawn(move || {
        let result = drive(&driving, &screen, &input);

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
            println!("menu_smoke: no adapter that can present, skipping: {error}");

            return Ok(());
        }
        Err(error) => return Err(format!("the run failed: {error}")),
    }

    driver
        .join()
        .map_err(|_| "the driver panicked".to_owned())??;

    println!(
        "menu_smoke: the menu was chosen {} times",
        ran.load(Ordering::SeqCst)
    );

    Ok(())
}
