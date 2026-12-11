//! A context menu in a window of its own on a virtual X server, chosen with a real pointer.
//!
//! `xdotool` right-clicks near the right edge of the window, moves the pointer into the menu, which
//! reaches past the window of the app, and clicks its first item. That the item ran shows that the
//! menu is a window of the system, that it stayed open as the pointer went into it, and that a click
//! in it chooses the item.
//!
//! One program, as winit makes one event loop to a process and wants it on the main thread. With no
//! display, no `xdotool` or no popups it says so and ends well. Run it with `ELG_GPU_SOFTWARE=1`.

use elg_app::{App, ViewContent, WindowDesc};
use elg_core::ErrorKind;
use elg_paint::Color;
use elg_ui::{ContextMenuExt, IntoView, Menu, MenuItem, Rectangle, ShapeExt};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const TITLE: &str = "Elegance menu smoke";

fn main() {
    let has_display = std::env::var_os("DISPLAY").is_some();

    if !has_display {
        println!("menu_smoke: no display, skipping");

        return;
    }

    if Command::new("xdotool").arg("version").output().is_err() {
        println!("menu_smoke: no xdotool, skipping");

        return;
    }

    match run() {
        Ok(()) => println!("menu_smoke: ok"),
        Err(message) => {
            eprintln!("menu_smoke: {message}");
            std::process::exit(1);
        }
    }
}

fn xdotool(args: &[&str]) -> Result<String, String> {
    let output = Command::new("xdotool")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;

    if !output.status.success() {
        return Err(format!("xdotool {args:?} failed"));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Where the window is on the screen, as `(x, y)`.
fn position_of(id: &str) -> Result<(i32, i32), String> {
    let text = xdotool(&["getwindowgeometry", "--shell", id])?;
    let value = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            .and_then(|number| number.parse::<i32>().ok())
            .ok_or_else(|| format!("no {name} in {text}"))
    };

    Ok((value("X")?, value("Y")?))
}

/// What the real pointer does, from a thread of its own while the app runs.
fn drive(ran: &AtomicU32) -> Result<(), String> {
    // The window is looked for for as long as a machine under load takes to start the app; what
    // the click does has a time of its own, from the click.
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut id = String::new();

    while Instant::now() < deadline {
        if let Ok(found) = xdotool(&["search", "--name", TITLE])
            && let Some(first) = found.lines().next()
        {
            id = first.to_owned();

            break;
        }

        std::thread::sleep(Duration::from_millis(100));
    }

    if id.is_empty() {
        return Err("the window was not found".into());
    }

    // Shown and drawn.
    std::thread::sleep(Duration::from_millis(1500));

    let (x, y) = position_of(&id)?;
    let (at_x, at_y) = (x + 230, y + 40);

    // The menu has its corner at the pointer, to the right of it where the display has room: its
    // first item is a little way in from there, outside the window of the app, which ends at 240.
    let (item_x, item_y) = (at_x + 30, at_y + 14);

    // The whole of it is tried again if it did not work: a machine under load may have lost the press
    // that opens the menu, which no click on the item makes up for. A press that finds the menu from
    // an attempt before it open closes it, and the next attempt opens it again.
    for _ in 0..5 {
        xdotool(&["mousemove", &at_x.to_string(), &at_y.to_string()])?;
        std::thread::sleep(Duration::from_millis(200));
        xdotool(&["click", "3"])?;
        std::thread::sleep(Duration::from_millis(1500));
        xdotool(&["mousemove", &item_x.to_string(), &item_y.to_string()])?;

        // The item is clicked until it is chosen: the menu may not be open yet, and a click that comes
        // before it lands outside the window of the app, which is nothing.
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(500));
            xdotool(&["click", "1"])?;
            std::thread::sleep(Duration::from_millis(500));

            if ran.load(Ordering::SeqCst) > 0 {
                return Ok(());
            }
        }
    }

    Err("the item was not chosen".into())
}

fn run() -> Result<(), String> {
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
        let result = drive(&driving);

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
