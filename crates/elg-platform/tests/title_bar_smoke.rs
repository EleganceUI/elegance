//! What a press on content that is under the title bar of a window does, with real input: it is the content's, and
//! the window moves only when the program asks for it. The window system would move the window for each such press
//! by itself, those on a button too.
//!
//! Only macOS puts content under a title bar. It is one program, as winit makes one event loop to a process, and it
//! says so and ends well where there is nothing to look at, or no way to make input; set `ELG_INPUT_REQUIRED` to
//! make the last a failure.

use elg_platform::windowing::WinitPlatform;
use elg_platform::windowing::synthetic::SyntheticInput;
use elg_platform::{
    Event, InputEvent, Platform, PointerButton, TitleBar, WindowDesc, WindowId, system_has_display,
};
use std::time::{Duration, Instant};

/// How far the pointer is dragged, to the right and down, in pixels.
const FAR: i32 = 80;

fn main() {
    if !cfg!(target_os = "macos") || !system_has_display() {
        return println!("title_bar_smoke: no content is under a title bar here, skipping");
    }

    let input = match SyntheticInput::new() {
        Ok(input) => input,
        Err(error) => {
            let required = std::env::var("ELG_INPUT_REQUIRED").is_ok_and(|v| !v.is_empty());

            eprintln!("title_bar_smoke: no way to make input: {error}");
            std::process::exit(i32::from(required));
        }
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

        platform.window(window).ok_or("no window")?.show();
        platform.focus_window_of(window);
        pump(&mut platform, Duration::from_millis(500));

        let (moved, heard) = drag(&mut platform, input, window, false)?;

        if moved != (0, 0) || !heard.is_the_whole_drag() {
            return Err(format!(
                "{title_bar:?}: a drag of the content moved the window by {moved:?}, and the content heard {heard:?}"
            ));
        }

        let (moved, _) = drag(&mut platform, input, window, true)?;

        // The window system may take the first of the way to see that it is a drag.
        if moved.0 < FAR / 2 || moved.1 < FAR / 2 {
            return Err(format!(
                "{title_bar:?}: the window was asked to move with the pointer and moved by {moved:?}"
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

/// Drags with the left button from a place in the title bar, away from the controls of the system, and says how far
/// the window went. With `ask` the program asks for the window to move, as it does for a press on a drag area.
fn drag(
    platform: &mut WinitPlatform,
    input: &SyntheticInput,
    window: WindowId,
    ask: bool,
) -> Result<((i32, i32), Heard), String> {
    let failed = |error: elg_core::Error| error.to_string();
    let before = platform.outer_position_of(window).ok_or("no position")?;
    let (x, y) = (before.0 + 400, before.1 + 24);
    let mut heard = Heard::default();

    input.move_pointer_to(x, y).map_err(failed)?;
    pump(platform, Duration::from_millis(100));
    input.button(PointerButton::Left, true).map_err(failed)?;
    heard.take(pump(platform, Duration::from_millis(100)));

    if ask {
        platform
            .window(window)
            .ok_or("no window")?
            .request_drag_move();
    }

    for step in 1..=8 {
        let far = FAR * step / 8;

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
