//! Real input into a real window on a virtual X server: `xdotool` moves the pointer, clicks, turns the
//! wheel and presses keys, and the platform must tell it as `InputEvent`s.
//!
//! It is one program, as winit makes one event loop to a process. With no display, or no `xdotool`,
//! it says so and ends well; set `ELG_INPUT_REQUIRED` to make that a failure.

use elg_platform::windowing::WinitPlatform;
use elg_platform::{
    Event, InputEvent, Key, Platform, PointerButton, WindowDesc, WindowId as PlatformWindowId,
};
use raw_window_handle::RawWindowHandle;
use std::process::Command;
use std::time::{Duration, Instant};

fn skip(why: &str) {
    if std::env::var("ELG_INPUT_REQUIRED").is_ok_and(|v| !v.is_empty()) {
        eprintln!("input_smoke: {why}");
        std::process::exit(1);
    }

    println!("input_smoke: {why}, skipping");
}

fn main() {
    if std::env::var_os("DISPLAY").is_none() {
        return skip("no X display");
    }

    if Command::new("xdotool").arg("version").output().is_err() {
        return skip("no xdotool");
    }

    match run() {
        Ok(()) => println!("input_smoke: ok"),
        Err(message) => {
            eprintln!("input_smoke: {message}");
            std::process::exit(1);
        }
    }
}

/// Pumps the platform for `time`, keeping the input events it gives.
fn pump(platform: &mut WinitPlatform, time: Duration) -> Vec<InputEvent> {
    let end = Instant::now() + time;
    let mut inputs = Vec::new();

    while let Some(event) = platform.wait_event(Some(end.saturating_duration_since(Instant::now())))
    {
        if let Event::Input { event, .. } = event {
            inputs.push(event);
        }
    }

    inputs
}

/// Runs `xdotool` and pumps for what it caused.
fn xdotool(platform: &mut WinitPlatform, args: &[&str]) -> Result<Vec<InputEvent>, String> {
    let status = Command::new("xdotool")
        .args(args)
        .status()
        .map_err(|e| e.to_string())?;

    if !status.success() {
        return Err(format!("xdotool {args:?} failed"));
    }

    Ok(pump(platform, Duration::from_millis(400)))
}

fn run() -> Result<(), String> {
    let mut platform = WinitPlatform::new().map_err(|e| e.to_string())?;

    let window: PlatformWindowId = platform
        .create_window(&WindowDesc {
            title: "Elegance input smoke".into(),
            size: (200.0, 150.0),
            ..WindowDesc::default()
        })
        .map_err(|e| e.to_string())?;

    let (scale, id) = {
        let known = platform.window(window).ok_or("no window")?;

        known.show();
        known.start_text_input(false);

        let id = match known.handles().map_err(|e| e.to_string())?.window {
            RawWindowHandle::Xlib(handle) => handle.window.to_string(),
            RawWindowHandle::Xcb(handle) => handle.window.get().to_string(),
            other => return Err(format!("not an X window: {other:?}")),
        };

        (known.scale(), id)
    };

    pump(&mut platform, Duration::from_millis(500));

    xdotool(&mut platform, &["windowfocus", "--sync", &id]).ok();

    // The pointer moves to a place in the window, in pixels from its corner.
    let moves = xdotool(&mut platform, &["mousemove", "--window", &id, "30", "45"])?;

    println!("moves: {moves:?}");

    let moved_to = moves.iter().rev().find_map(|e| match e {
        InputEvent::PointerMoved { position, .. } => Some(*position),
        _ => None,
    });

    let expected = (30.0 / scale, 45.0 / scale);

    match moved_to {
        Some(p) if (p.0 - expected.0).abs() < 1.0 && (p.1 - expected.1).abs() < 1.0 => {}
        other => {
            return Err(format!(
                "the pointer was told at {other:?}, not {expected:?}"
            ));
        }
    }

    // Two clicks close together: presses of 1 and 2 clicks, and releases that say the same.
    let clicks = xdotool(
        &mut platform,
        &["click", "--repeat", "2", "--delay", "50", "1"],
    )?;

    println!("clicks: {clicks:?}");

    let counts: Vec<(bool, u32)> = clicks
        .iter()
        .filter_map(|e| match e {
            InputEvent::PointerButton {
                pressed,
                clicks,
                button: PointerButton::Left,
                ..
            } => Some((*pressed, *clicks)),
            _ => None,
        })
        .collect();

    if counts != vec![(true, 1), (false, 1), (true, 2), (false, 2)] {
        return Err(format!("the clicks were told as {counts:?}"));
    }

    // The wheel: button 4 is up and button 5 down; scrolling down is toward the end, which is positive.
    for (button, down) in [("4", false), ("5", true)] {
        let scrolled = xdotool(&mut platform, &["click", button])?;

        println!("wheel {button}: {scrolled:?}");

        let dy: f32 = scrolled
            .iter()
            .filter_map(|e| match e {
                InputEvent::Scroll { dy, .. } => Some(*dy),
                _ => None,
            })
            .sum();

        if (dy > 0.0) != down || dy == 0.0 {
            return Err(format!("the wheel button {button} scrolled by {dy}"));
        }
    }

    // Keys: the key by its meaning, and the text it made.
    let keys = xdotool(&mut platform, &["key", "a"])?;

    println!("keys: {keys:?}");

    let pressed = keys.iter().any(|e| {
        matches!(
            e,
            InputEvent::Key {
                pressed: true,
                key: Key::Letter('A'),
                ..
            }
        )
    });
    let text = keys
        .iter()
        .any(|e| matches!(e, InputEvent::TextCommit(t) if t == "a"));

    if !pressed || !text {
        return Err(format!("the key a was told as {keys:?}"));
    }

    let shifted = xdotool(&mut platform, &["key", "shift+1"])?;

    println!("shifted: {shifted:?}");

    let digit = shifted.iter().any(|e| {
        matches!(
            e,
            InputEvent::Key {
                pressed: true,
                key: Key::Digit(1),
                modifiers,
                ..
            } if modifiers.shift
        )
    });
    let bang = shifted
        .iter()
        .any(|e| matches!(e, InputEvent::TextCommit(t) if t == "!"));

    if !digit || !bang {
        return Err(format!("shift+1 was told as {shifted:?}"));
    }

    // The pointer leaves the window.
    let left = xdotool(&mut platform, &["mousemove", "900", "700"])?;

    println!("left: {left:?}");

    if !left.contains(&InputEvent::PointerLeft) {
        return Err(format!("leaving was told as {left:?}"));
    }

    platform.destroy_window(window);

    Ok(())
}
