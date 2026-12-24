//! What a press on content that is under the title bar of a window does, with real input: it is the content's, and
//! the window moves only where `set_drag_areas` says it does. The window system would move the window for each such
//! press by itself, those on a button too.
//!
//! Only macOS puts content under a title bar. It is one program, as winit makes one event loop to a process, and it
//! says so and ends well where there is nothing to look at, or no way to make input; set `ELG_INPUT_REQUIRED` to
//! make the last a failure.

use elg_geometry::Rect;
use elg_platform::windowing::WinitPlatform;
use elg_platform::windowing::synthetic::SyntheticInput;
use elg_platform::{
    Event, InputEvent, Platform, PointerButton, TitleBar, WindowDesc, WindowId, system_has_display,
};
use std::time::{Duration, Instant};

/// How far the pointer is dragged, to the right and down, in points.
const FAR_POINTS: f32 = 60.0;

fn skip(why: &str) {
    if std::env::var("ELG_INPUT_REQUIRED").is_ok_and(|v| !v.is_empty()) {
        eprintln!("title_bar_smoke: {why}");
        std::process::exit(1);
    }

    println!("title_bar_smoke: {why}, skipping");
}

fn main() {
    if !cfg!(target_os = "macos") {
        return println!("title_bar_smoke: no content is under a title bar here, skipping");
    }

    if !system_has_display() {
        return skip("no display");
    }

    let input = match SyntheticInput::new() {
        Ok(input) => input,
        Err(error) => return skip(&format!("no way to make input: {error}")),
    };

    match run(&input) {
        Ok(()) => println!("title_bar_smoke: ok"),
        Err(message) => {
            eprintln!("title_bar_smoke: {message}");
            std::process::exit(1);
        }
    }
}

fn run(input: &SyntheticInput) -> Result<(), String> {
    let mut platform = WinitPlatform::new().map_err(|error| error.to_string())?;

    for title_bar in [TitleBar::Integrated, TitleBar::Hidden] {
        let window = platform
            .create_window(&WindowDesc {
                title: "Elegance title bar smoke".into(),
                size: (420.0, 200.0),
                title_bar,
                ..WindowDesc::default()
            })
            .map_err(|error| error.to_string())?;

        let scale = {
            let known = platform.window(window).ok_or("no window")?;

            known.show();
            known.scale()
        };

        platform.focus_window_of(window);
        pump(&mut platform, Duration::from_millis(500));

        // With no drag areas set, dragging inside the title bar stays the content's.
        let (moved, heard) = drag(&mut platform, input, window, scale, (220.0, 14.0))?;

        if moved != (0, 0) || !heard.is_the_whole_drag() {
            return Err(format!(
                "{title_bar:?}: a drag with no drag areas moved the window by {moved:?}, and the content heard {heard:?}"
            ));
        }

        // With drag areas flanking a carved-out button at x = 180..280, dragging the button still
        // stays the content's while dragging in the open area beside it moves the window natively.
        platform
            .window(window)
            .ok_or("no window")?
            .set_drag_areas(&[
                Rect::new(80.0, 0.0, 100.0, 40.0),
                Rect::new(280.0, 0.0, 120.0, 40.0),
            ]);
        pump(&mut platform, Duration::from_millis(100));

        let (moved, heard) = drag(&mut platform, input, window, scale, (220.0, 14.0))?;

        if moved != (0, 0) || !heard.is_the_whole_drag() {
            return Err(format!(
                "{title_bar:?}: a drag on a carved-out button moved the window by {moved:?}, and the content heard {heard:?}"
            ));
        }

        let (moved, _) = drag(&mut platform, input, window, scale, (320.0, 14.0))?;
        let min_move = (FAR_POINTS * scale * 0.5) as i32;

        if moved.0 < min_move || moved.1 < min_move {
            return Err(format!(
                "{title_bar:?}: a drag in the drag area moved the window by {moved:?}"
            ));
        }

        platform.destroy_window(window);
    }

    Ok(())
}

/// What the content was told of a drag.
#[derive(Debug, Default)]
struct Heard {
    pressed: usize,
    moves: usize,
    released: usize,
}

impl Heard {
    fn is_the_whole_drag(&self) -> bool {
        self.pressed == 1 && self.released == 1 && self.moves > 1
    }

    fn take(&mut self, events: Vec<InputEvent>) {
        for event in events {
            match event {
                InputEvent::PointerButton { pressed: true, .. } => self.pressed += 1,
                InputEvent::PointerButton { pressed: false, .. } => self.released += 1,
                InputEvent::PointerMoved { .. } if self.pressed > 0 => self.moves += 1,
                _ => {}
            }
        }
    }
}

/// Drags with the left button from `at` (points from the window's top left) and says how far the
/// window moved in pixels.
fn drag(
    platform: &mut WinitPlatform,
    input: &SyntheticInput,
    window: WindowId,
    scale: f32,
    at: (f32, f32),
) -> Result<((i32, i32), Heard), String> {
    let failed = |error: elg_core::Error| error.to_string();
    let before = platform.outer_position_of(window).ok_or("no position")?;
    let (x, y) = (
        before.0 + (at.0 * scale) as i32,
        before.1 + (at.1 * scale) as i32,
    );
    let far_px = (FAR_POINTS * scale) as i32;
    let mut heard = Heard::default();

    input.move_pointer_to(x, y).map_err(failed)?;
    pump(platform, Duration::from_millis(100));
    input.button(PointerButton::Left, true).map_err(failed)?;
    heard.take(pump(platform, Duration::from_millis(16)));

    for step in 1..=8 {
        let far = far_px * step / 8;

        input.move_pointer_to(x + far, y + far).map_err(failed)?;
        heard.take(pump(platform, Duration::from_millis(16)));
    }

    input.button(PointerButton::Left, false).map_err(failed)?;
    heard.take(pump(platform, Duration::from_millis(300)));

    let after = platform.outer_position_of(window).ok_or("no position")?;

    Ok(((after.0 - before.0, after.1 - before.1), heard))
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
