//! What is the same in how each platform turns what the user did into [`InputEvent`](crate::InputEvent)s:
//! how presses are counted as clicks, how far a notch of a wheel scrolls, and what a key press says.
//! They are choices of this port, where the C++ and the window systems leave something open.

// Without the window system and off the web nothing uses it, and its tests do.
#![cfg_attr(not(any(feature = "system", target_arch = "wasm32")), allow(dead_code))]

use crate::{InputEvent, Key, Modifiers, PointerButton, PointerSource, WindowId};
use std::collections::HashMap;

/// How long after a press another press of the same button still counts toward the same click.
const CLICK_TIME: f64 = 0.5;

/// How far, in points, the pointer may be from the first press for that.
const CLICK_DISTANCE: f32 = 4.0;

/// How far, in points, a finger tap may be from the first tap to count as a multi-tap.
const TOUCH_CLICK_DISTANCE: f32 = 16.0;

/// How far a notch of a wheel scrolls, in points.
pub(crate) const POINTS_PER_NOTCH: f32 = 48.0;

/// The press that the next one may be the second of.
struct LastPress {
    window: WindowId,
    button: PointerButton,
    source: PointerSource,
    position: (f32, f32),
    time: f64,
    clicks: u32,
}

/// Counts presses as clicks: a press is the second of two when it comes soon after the one before it
/// and close to where that was, and a release says what its press said.
#[derive(Default)]
pub(crate) struct Clicks {
    last: Option<LastPress>,
    /// How many clicks each button that is held was pressed as, for its release to say.
    held: HashMap<(WindowId, PointerButton), u32>,
}

impl Clicks {
    /// A press of `button` at `position` (in points) at time `now` (in seconds): how many presses it
    /// is the last of.
    pub(crate) fn press(
        &mut self,
        window: WindowId,
        button: PointerButton,
        source: PointerSource,
        position: (f32, f32),
        now: f64,
    ) -> u32 {
        let slop = match source {
            PointerSource::Touch => TOUCH_CLICK_DISTANCE,
            PointerSource::Mouse | PointerSource::Pen => CLICK_DISTANCE,
        };
        let continues = self.last.as_ref().is_some_and(|last| {
            last.window == window
                && last.button == button
                && last.source == source
                && now - last.time <= CLICK_TIME
                && (last.position.0 - position.0).hypot(last.position.1 - position.1) <= slop
        });

        let clicks = match (&self.last, continues) {
            (Some(last), true) => last.clicks + 1,
            _ => 1,
        };

        self.last = Some(LastPress {
            window,
            button,
            source,
            position,
            time: now,
            clicks,
        });

        self.held.insert((window, button), clicks);

        clicks
    }

    /// A release of `button`: what its press said, or 1 for a release that has no press.
    pub(crate) fn release(&mut self, window: WindowId, button: PointerButton) -> u32 {
        self.held.remove(&(window, button)).unwrap_or(1)
    }

    /// A press was cancelled by the system: forget its held count and break any multi-click chain.
    pub(crate) fn cancel(&mut self, window: WindowId, button: PointerButton) {
        self.held.remove(&(window, button));

        if self
            .last
            .as_ref()
            .is_some_and(|p| p.window == window && p.button == button)
        {
            self.last = None;
        }
    }

    /// The window is gone: nothing is kept of it.
    pub(crate) fn forget(&mut self, window: WindowId) {
        self.held.retain(|(held_in, _), _| *held_in != window);

        if self.last.as_ref().is_some_and(|p| p.window == window) {
            self.last = None;
        }
    }
}

/// What a key press or release is told as: the key, and the text it made if text is being taken. A
/// key held with Control or the Super key makes no text, and nor does one that made control
/// characters.
pub(crate) fn key_events(
    pressed: bool,
    key: Key,
    repeat: bool,
    text: Option<&str>,
    text_input: bool,
    modifiers: Modifiers,
) -> Vec<InputEvent> {
    let mut events = vec![InputEvent::Key {
        pressed,
        key,
        modifiers,
        repeat,
    }];

    let makes_text = pressed
        && text_input
        && !modifiers.control
        && !modifiers.super_key
        && text.is_some_and(|t| !t.is_empty() && !t.chars().any(char::is_control));

    if makes_text && let Some(text) = text {
        events.push(InputEvent::TextCommit(text.to_owned()));
    }

    events
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: PointerButton = PointerButton::Left;
    const MOUSE: PointerSource = PointerSource::Mouse;
    const TOUCH: PointerSource = PointerSource::Touch;
    const WINDOW: WindowId = WindowId(1);

    #[test]
    fn presses_close_together_in_time_and_place_count_up_and_a_release_says_what_its_press_did() {
        let mut clicks = Clicks::default();

        assert_eq!(clicks.press(WINDOW, LEFT, MOUSE, (10.0, 10.0), 0.0), 1);
        assert_eq!(clicks.release(WINDOW, LEFT), 1);
        assert_eq!(clicks.press(WINDOW, LEFT, MOUSE, (12.0, 10.0), 0.3), 2);
        assert_eq!(clicks.release(WINDOW, LEFT), 2);
        assert_eq!(clicks.press(WINDOW, LEFT, MOUSE, (12.0, 10.0), 0.6), 3);

        // Too late, too far, another button, another source or another window start again.
        assert_eq!(clicks.press(WINDOW, LEFT, MOUSE, (12.0, 10.0), 1.2), 1);
        assert_eq!(clicks.press(WINDOW, LEFT, MOUSE, (40.0, 10.0), 1.3), 1);
        assert_eq!(
            clicks.press(WINDOW, PointerButton::Right, MOUSE, (40.0, 10.0), 1.4),
            1
        );
        assert_eq!(
            clicks.press(WindowId(2), PointerButton::Right, MOUSE, (40.0, 10.0), 1.5),
            1
        );

        // Touch allows wider slop (up to 16pt) and does not chain with mouse clicks.
        assert_eq!(clicks.press(WINDOW, LEFT, TOUCH, (10.0, 10.0), 2.0), 1);
        assert_eq!(clicks.press(WINDOW, LEFT, TOUCH, (22.0, 10.0), 2.2), 2);
        clicks.cancel(WINDOW, LEFT);
        assert_eq!(clicks.press(WINDOW, LEFT, TOUCH, (22.0, 10.0), 2.3), 1);

        // A release that has no press says one.
        assert_eq!(clicks.release(WindowId(3), LEFT), 1);
    }

    #[test]
    fn a_window_that_is_forgotten_starts_its_clicks_again() {
        let mut clicks = Clicks::default();

        clicks.press(WINDOW, LEFT, MOUSE, (1.0, 1.0), 0.0);
        clicks.forget(WINDOW);

        assert_eq!(clicks.press(WINDOW, LEFT, MOUSE, (1.0, 1.0), 0.1), 1);
        assert_eq!(clicks.release(WINDOW, LEFT), 1);
    }

    #[test]
    fn a_key_makes_text_only_when_text_is_taken_and_no_command_key_is_held() {
        let text = |input, modifiers| {
            key_events(true, Key::Letter('A'), false, Some("a"), input, modifiers)
        };
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };

        assert_eq!(text(false, Modifiers::default()).len(), 1);
        assert_eq!(text(true, Modifiers::default()).len(), 2);
        assert_eq!(text(true, ctrl).len(), 1);
        assert_eq!(
            key_events(
                true,
                Key::Enter,
                false,
                Some("\r"),
                true,
                Modifiers::default()
            )
            .len(),
            1,
            "a control character is no text"
        );
        assert_eq!(
            key_events(
                false,
                Key::Letter('A'),
                false,
                Some("a"),
                true,
                Modifiers::default()
            )
            .len(),
            1,
            "a release makes none"
        );
    }
}
