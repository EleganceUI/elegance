//! A tooltip in a window of its own on a virtual X server: it shows when the pointer rests on its
//! view, and the pointer goes through it, so that what is under the pointer is still the window of
//! the app where the tooltip overlaps the view.
//!
//! One program, as winit makes one event loop to a process and wants it on the main thread. With no
//! display, no `xdotool` or no popups it says so and ends well. Run it with `ELG_GPU_SOFTWARE=1`.

use elg_app::{App, ViewContent, WindowDesc};
use elg_core::ErrorKind;
use elg_paint::Color;
use elg_ui::{IntoView, Rectangle, ShapeExt, TooltipExt, TooltipOptions, ViewExt};
use std::process::Command;
use std::time::{Duration, Instant};

const TITLE: &str = "Elegance tooltip smoke";

fn main() {
    if std::env::var_os("DISPLAY").is_none() {
        println!("tooltip_smoke: no display, skipping");

        return;
    }

    if Command::new("xdotool").arg("version").output().is_err() {
        println!("tooltip_smoke: no xdotool, skipping");

        return;
    }

    match run() {
        Ok(()) => println!("tooltip_smoke: ok"),
        Err(message) => {
            eprintln!("tooltip_smoke: {message}");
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

/// How many windows the root has: the app's and, while a tooltip shows, the tooltip's.
fn windows_on_screen() -> usize {
    Command::new("xwininfo")
        .args(["-root", "-children"])
        .output()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|line| line.trim_start().starts_with("0x"))
                .count()
        })
        .unwrap_or(0)
}

fn drive() -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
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

    std::thread::sleep(Duration::from_millis(800));

    let before = windows_on_screen();

    // On the lower edge of the view, which is 40 high in the middle of 160: the tooltip is below it
    // and reaches a little over it, with the room around its panel.
    xdotool(&["mousemove", "--window", &id, "120", "98"])?;
    xdotool(&["mousemove_relative", "--", "1", "0"])?;

    let shown = loop {
        if windows_on_screen() > before {
            break true;
        }

        if Instant::now() > deadline {
            break false;
        }

        std::thread::sleep(Duration::from_millis(100));
    };

    if !shown {
        return Err("the tooltip did not show".into());
    }

    std::thread::sleep(Duration::from_millis(300));

    // What is under the pointer is the window of the app: the tooltip lets the pointer through.
    let location = xdotool(&["getmouselocation", "--shell"])?;
    let under = location
        .lines()
        .find_map(|line| line.strip_prefix("WINDOW="))
        .unwrap_or_default();

    if windows_on_screen() <= before {
        return Err("the tooltip went when the pointer moved a little".into());
    }

    if under != id {
        return Err(format!("the window under the pointer is {under}, not {id}"));
    }

    Ok(())
}

fn run() -> Result<(), String> {
    let view = Rectangle
        .fill(Color::hex(0xDDDDDD))
        .frame(100.0, 40.0)
        .tooltip_text(
            "A short hint",
            TooltipOptions {
                delay: 0.0,
                ..TooltipOptions::default()
            },
        )
        .into_view();
    let app = App::new();
    let handle = app.handle();
    let driver = std::thread::spawn(move || {
        let result = drive();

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
