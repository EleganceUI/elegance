//! Real input into a real window, made by Elegance's own `SyntheticInput` (the XTest extension of an X server,
//! `SendInput` of Windows, the events of Quartz of macOS): the pointer moves, clicks, the wheel turns and keys are
//! pressed, and the platform must tell it as `InputEvent`s, the same on every system.
//!
//! It is one program, as winit makes one event loop to a process. With no window system, or none that lets a
//! program make input (a Wayland session), it says so and ends well; set `ELG_INPUT_REQUIRED` to make that a
//! failure.

use elg_platform::windowing::WinitPlatform;
use elg_platform::windowing::synthetic::{SyntheticInput, SyntheticKey};
use elg_platform::{
    Event, InputEvent, Key, Platform, PointerButton, WindowDesc, WindowId as PlatformWindowId,
};
use std::time::{Duration, Instant};

fn skip(why: &str) {
    if std::env::var("ELG_INPUT_REQUIRED").is_ok_and(|v| !v.is_empty()) {
        eprintln!("input_smoke: {why}");
        std::process::exit(1);
    }

    println!("input_smoke: {why}, skipping");
}

fn main() {
    if !elg_platform::system_has_display() {
        return skip("no display");
    }

    let input = match SyntheticInput::new() {
        Ok(input) => input,
        Err(error) => return skip(&format!("no way to make input: {error}")),
    };

    match run(&input) {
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

/// Makes input and pumps for what it caused.
fn act(
    platform: &mut WinitPlatform,
    input: impl FnOnce() -> Result<(), elg_core::Error>,
) -> Result<Vec<InputEvent>, String> {
    input().map_err(|error| error.to_string())?;

    Ok(pump(platform, Duration::from_millis(400)))
}

fn run(input: &SyntheticInput) -> Result<(), String> {
    let mut platform = WinitPlatform::new().map_err(|e| e.to_string())?;

    let window: PlatformWindowId = platform
        .create_window(&WindowDesc {
            title: "Elegance input smoke".into(),
            size: (200.0, 150.0),
            ..WindowDesc::default()
        })
        .map_err(|e| e.to_string())?;

    let scale = {
        let known = platform.window(window).ok_or("no window")?;

        known.show();
        known.start_text_input(false);

        known.scale()
    };

    pump(&mut platform, Duration::from_millis(500));

    // Where the content of the window is on the screen, which the input is made at.
    let (origin_x, origin_y) = platform
        .inner_position_of(window)
        .ok_or("the window system does not say where the window is")?;

    // Keys go to the window that has the focus: asked of the window system, and of the server where nothing
    // else gives it (an X server with no window manager).
    platform.focus_window_of(window);

    let handle = platform
        .window(window)
        .ok_or("no window")?
        .handles()
        .map_err(|error| error.to_string())?
        .window;

    input.focus(handle).map_err(|error| error.to_string())?;
    pump(&mut platform, Duration::from_millis(300));

    // The pointer moves to a place in the window, in pixels from its corner.
    let moves = act(&mut platform, || {
        input.move_pointer_to(origin_x + 30, origin_y + 45)
    })?;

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
    let clicks = act(&mut platform, || {
        input.click(PointerButton::Left, 2, Duration::from_millis(50))
    })?;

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
        let screen = elg_platform::windowing::synthetic::ScreenView::new()
            .map(|screen| screen.describe_pointer())
            .unwrap_or_default();

        return Err(format!("the clicks were told as {counts:?}; {screen}"));
    }

    // The wheel up and down: each is told, the two the opposite ways, and scrolling down is toward the end, which is
    // positive, where the system does not turn the wheel round. macOS may, as it does a device's where scrolling is
    // "natural" (`SyntheticInput::wheel`), so there the way of each is the system's.
    let mut scrolled_by = Vec::new();

    for (name, notches) in [("up", -1), ("down", 1)] {
        let scrolled = act(&mut platform, || input.wheel(notches))?;

        println!("wheel {name}: {scrolled:?}");

        let dy: f32 = scrolled
            .iter()
            .filter_map(|e| match e {
                InputEvent::Scroll { dy, .. } => Some(*dy),
                _ => None,
            })
            .sum();

        if dy == 0.0 {
            return Err(format!("the wheel {name} did not scroll"));
        }

        scrolled_by.push(dy);
    }

    let (up, down) = (scrolled_by[0], scrolled_by[1]);
    let either_way = cfg!(target_os = "macos");

    if up.signum() == down.signum() || (!either_way && down < 0.0) {
        return Err(format!("the wheel scrolled by {up} up and by {down} down"));
    }

    // Keys: the key by its meaning, and the text it made.
    let keys = act(&mut platform, || {
        input.tap(SyntheticKey::Letter('a'), false)
    })?;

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

    let shifted = act(&mut platform, || input.tap(SyntheticKey::Digit(1), true))?;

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
    let left = act(&mut platform, || {
        input.move_pointer_to(origin_x + 400, origin_y + 300)
    })?;

    println!("left: {left:?}");

    if !left.contains(&InputEvent::PointerLeft) {
        return Err(format!("leaving was told as {left:?}"));
    }

    platform.destroy_window(window);

    Ok(())
}
