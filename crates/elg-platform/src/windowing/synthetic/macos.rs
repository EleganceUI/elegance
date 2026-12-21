//! Input through the events of Quartz, which the system takes for those of the devices when they are posted
//! where the devices' are. The system may ask the program for the permission to control the computer first.

use super::{SyntheticKey, failed, unsupported};
use crate::PointerButton;
use elg_core::Error;
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGDisplayCopyDisplayMode, CGDisplayMode, CGEvent, CGEventFlags, CGEventTapLocation,
    CGEventType, CGMainDisplayID, CGMouseButton, CGPreflightPostEventAccess, CGScrollEventUnit,
};
use std::cell::Cell;

const KEY_SHIFT: u16 = 56;
const KEY_ESCAPE: u16 = 53;
const KEY_RETURN: u16 = 36;

pub(super) struct Input {
    /// How many pixels of the main display are a point: the events are at places in points, and a place that is
    /// given in pixels (as the position of a window is) is that much further than it says on a display of more
    /// pixels to the point.
    pixels_per_point: f64,
    /// Where the pointer was put: the events of the buttons say where they are.
    at: Cell<(f64, f64)>,
    /// Whether the shift key is held, which the events of the keys say.
    shift: Cell<bool>,
}

/// The code of the key of the letter on a keyboard of the US layout, which the codes are of.
fn letter_code(letter: char) -> Option<u16> {
    Some(match letter.to_ascii_lowercase() {
        'a' => 0,
        's' => 1,
        'd' => 2,
        'f' => 3,
        'h' => 4,
        'g' => 5,
        'z' => 6,
        'x' => 7,
        'c' => 8,
        'v' => 9,
        'b' => 11,
        'q' => 12,
        'w' => 13,
        'e' => 14,
        'r' => 15,
        'y' => 16,
        't' => 17,
        'o' => 31,
        'u' => 32,
        'i' => 34,
        'p' => 35,
        'l' => 37,
        'j' => 38,
        'k' => 40,
        'n' => 45,
        'm' => 46,
        _ => return None,
    })
}

/// The code of the key of the digit on the row above the letters.
fn digit_code(digit: u8) -> Option<u16> {
    Some(match digit {
        0 => 29,
        1 => 18,
        2 => 19,
        3 => 20,
        4 => 21,
        5 => 23,
        6 => 22,
        7 => 26,
        8 => 28,
        9 => 25,
        _ => return None,
    })
}

/// Whether the system turns the wheel round for the content ("natural" scrolling, in the settings of the trackpad and
/// the mouse), which it does to the events that a program posts as to those of the devices. It is a setting of the
/// global domain; where it was never set, it is the system's default, which is natural.
fn scrolling_is_natural() -> bool {
    use objc2_foundation::{NSUserDefaults, ns_string};

    let defaults = NSUserDefaults::standardUserDefaults();
    let key = ns_string!("com.apple.swipescrolldirection");

    defaults.objectForKey(key).is_none() || defaults.boolForKey(key)
}

fn post(event: Option<CFRetained<CGEvent>>) -> Result<(), Error> {
    let event = event.ok_or_else(|| failed("input", "the system made no event"))?;

    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));

    Ok(())
}

impl Input {
    pub(super) fn new() -> Result<Self, Error> {
        // Without the permission to control the computer the system drops the events that a program posts, and
        // a test would fail with nothing said of why.
        if !CGPreflightPostEventAccess() {
            return Err(failed(
                "input",
                "this program may not control the computer: allow whatever runs it in Privacy & Security, Accessibility",
            ));
        }

        let mode = CGDisplayCopyDisplayMode(CGMainDisplayID());
        let pixels = CGDisplayMode::pixel_width(mode.as_deref());
        let points = CGDisplayMode::width(mode.as_deref());
        let pixels_per_point = if points > 0 && pixels > 0 {
            pixels as f64 / points as f64
        } else {
            1.0
        };

        Ok(Self {
            pixels_per_point,
            at: Cell::new((0.0, 0.0)),
            shift: Cell::new(false),
        })
    }

    fn point(&self) -> CGPoint {
        let (x, y) = self.at.get();

        CGPoint { x, y }
    }

    pub(super) fn move_pointer_to(&self, x: i32, y: i32) -> Result<(), Error> {
        self.at.set((
            f64::from(x) / self.pixels_per_point,
            f64::from(y) / self.pixels_per_point,
        ));

        post(CGEvent::new_mouse_event(
            None,
            CGEventType::MouseMoved,
            self.point(),
            CGMouseButton::Left,
        ))
    }

    pub(super) fn button(&self, button: PointerButton, pressed: bool) -> Result<(), Error> {
        let (down, up, which) = match button {
            PointerButton::Left => (
                CGEventType::LeftMouseDown,
                CGEventType::LeftMouseUp,
                CGMouseButton::Left,
            ),
            PointerButton::Right => (
                CGEventType::RightMouseDown,
                CGEventType::RightMouseUp,
                CGMouseButton::Right,
            ),
            PointerButton::Middle | PointerButton::Other => (
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
                CGMouseButton::Center,
            ),
        };

        post(CGEvent::new_mouse_event(
            None,
            if pressed { down } else { up },
            self.point(),
            which,
        ))
    }

    pub(super) fn wheel(&self, notches: i32) -> Result<(), Error> {
        // A positive distance of the wheel is up, which moves the content toward its start; where the system turns the
        // wheel round ("natural" scrolling), it moves it toward the end, which is what the notches say.
        let distance = if scrolling_is_natural() {
            notches
        } else {
            notches.saturating_neg()
        };

        post(CGEvent::new_scroll_wheel_event2(
            None,
            CGScrollEventUnit::Line,
            1,
            distance,
            0,
            0,
        ))
    }

    /// The platform asks the window system for the focus of a window (`focus_window_of`): there is nothing to do here.
    pub(super) fn focus(&self, _window: raw_window_handle::RawWindowHandle) -> Result<(), Error> {
        Ok(())
    }

    pub(super) fn key(&self, key: SyntheticKey, pressed: bool) -> Result<(), Error> {
        let code = match key {
            SyntheticKey::Letter(letter) => letter_code(letter),
            SyntheticKey::Digit(digit) => digit_code(digit),
            SyntheticKey::Shift => Some(KEY_SHIFT),
            SyntheticKey::Escape => Some(KEY_ESCAPE),
            SyntheticKey::Return => Some(KEY_RETURN),
        }
        .ok_or_else(|| failed("the keyboard has no key", format!("{key:?}")))?;

        if key == SyntheticKey::Shift {
            self.shift.set(pressed);
        }

        let event = CGEvent::new_keyboard_event(None, code, pressed);

        // The modifiers that are held are in the flags of each event of a key.
        if let Some(event) = &event {
            let flags = if self.shift.get() {
                CGEventFlags::MaskShift
            } else {
                CGEventFlags::empty()
            };

            CGEvent::set_flags(Some(event), flags);
        }

        post(event)
    }
}

/// Popups are panels in the window on this system, and the screen is not shown to a program.
pub(super) struct Screen;

impl Screen {
    pub(super) fn new() -> Result<Self, Error> {
        Err(unsupported())
    }

    pub(super) fn find_by_title(&self, _: &str) -> Result<Option<u32>, Error> {
        Err(unsupported())
    }

    pub(super) fn origin_of(&self, _: u32) -> Result<(i32, i32), Error> {
        Err(unsupported())
    }

    pub(super) fn windows_on_screen(&self) -> Result<usize, Error> {
        Err(unsupported())
    }

    pub(super) fn window_under_pointer(&self) -> Result<u32, Error> {
        Err(unsupported())
    }
}
