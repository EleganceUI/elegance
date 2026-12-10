//! Floating content for the screen in a popup window of the system, on a virtual X server.
//!
//! One program, as winit makes one event loop to a process and wants it on the main thread. With no
//! display, or on a window system that has no popups, it says so and ends well. The adapter must be
//! one that can present, which under a virtual X server is the CPU one: run it with
//! `ELG_GPU_SOFTWARE=1`.

use elg_app::{App, ViewContent, WindowDesc};
use elg_core::ErrorKind;
use elg_paint::Color;
use elg_reactive::State;
use elg_ui::{FloatingExt, FloatingOptions, IntoView, Rectangle, ShapeExt, ViewExt, canvas};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

fn main() {
    let has_display =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();

    if !has_display {
        println!("popup_smoke: no display, skipping");

        return;
    }

    match run() {
        Ok(()) => println!("popup_smoke: ok"),
        Err(message) => {
            eprintln!("popup_smoke: {message}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<(), String> {
    let drawn = Arc::new(AtomicU32::new(0));
    let counted = drawn.clone();
    let shown = State::new(true);
    let view = Rectangle
        .fill(Color::hex(0xFF3B30))
        .frame(60.0, 24.0)
        .floating(
            shown.binding(),
            move || {
                let counted = counted.clone();

                // Drawn in the window of the popup, which is the only place it is.
                canvas(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                })
                .frame(80.0, 40.0)
            },
            FloatingOptions::default(),
        )
        .into_view();
    let app = App::new();
    let handle = app.handle();

    app.window(
        WindowDesc::new("Elegance popup smoke").size(240, 160),
        ViewContent::new(view),
    );

    // Ends the run a little after the popup was drawn, or after a while if it never is.
    let watching = drawn.clone();

    std::thread::spawn(move || {
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(50));

            if watching.load(Ordering::SeqCst) > 0 {
                std::thread::sleep(Duration::from_millis(200));

                break;
            }
        }

        handle.quit();
    });

    match app.run() {
        Ok(_) => {}
        Err(error)
            if error.kind() == ErrorKind::Gpu && std::env::var_os("ELG_GPU_REQUIRED").is_none() =>
        {
            println!("popup_smoke: no adapter that can present, skipping: {error}");

            return Ok(());
        }
        Err(error) => return Err(format!("the run failed: {error}")),
    }

    if drawn.load(Ordering::SeqCst) == 0 {
        return Err("the content of the popup was never drawn".into());
    }

    println!(
        "popup_smoke: the popup was drawn {} times",
        drawn.load(Ordering::SeqCst)
    );

    Ok(())
}
