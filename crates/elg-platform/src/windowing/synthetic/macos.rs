//! Input through the events of Quartz, which the system takes for those of the devices when they are posted
//! where the devices' are. The system may ask the program for the permission to control the computer first.

use super::{SyntheticKey, failed};
use crate::PointerButton;
use elg_core::Error;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, msg_send};
use objc2_app_kit::{NSWindow, NSWindowStyleMask};
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGError, CGEvent, CGEventFlags,
    CGEventTapLocation, CGEventType, CGMainDisplayID, CGMouseButton, CGPreflightPostEventAccess,
    CGScrollEventUnit, CGWarpMouseCursorPosition, CGWindowListCopyWindowInfo, CGWindowListOption,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString};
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
    /// Which pointer button is held, so a move sends the matching drag event.
    held: Cell<Option<PointerButton>>,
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
            held: Cell::new(None),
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

        // The cursor itself goes there too: a posted move does not always take it along, and what is
        // under the cursor (`ScreenView::window_under_pointer`) is read from the cursor.
        let warped = CGWarpMouseCursorPosition(self.point());

        if warped != CGError::Success {
            return Err(failed(
                "the pointer",
                format!("the cursor was not moved: {warped:?}"),
            ));
        }

        let (kind, which) = match self.held.get() {
            Some(PointerButton::Left) => (CGEventType::LeftMouseDragged, CGMouseButton::Left),
            Some(PointerButton::Right) => (CGEventType::RightMouseDragged, CGMouseButton::Right),
            Some(
                PointerButton::Middle
                | PointerButton::Back
                | PointerButton::Forward
                | PointerButton::Other,
            ) => (CGEventType::OtherMouseDragged, CGMouseButton::Center),
            None => (CGEventType::MouseMoved, CGMouseButton::Left),
        };

        post(CGEvent::new_mouse_event(None, kind, self.point(), which))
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
            PointerButton::Middle
            | PointerButton::Back
            | PointerButton::Forward
            | PointerButton::Other => (
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
                CGMouseButton::Center,
            ),
        };

        if pressed {
            self.held.set(Some(button));
        } else if self.held.get() == Some(button) {
            self.held.set(None);
        }

        post(CGEvent::new_mouse_event(
            None,
            if pressed { down } else { up },
            self.point(),
            which,
        ))
    }

    pub(super) fn wheel(&self, notches: i32) -> Result<(), Error> {
        // A positive distance is up, which is the other way from the notches.
        post(CGEvent::new_scroll_wheel_event2(
            None,
            CGScrollEventUnit::Line,
            1,
            notches.saturating_neg(),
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

/// What the window server shows of the windows of this program, through its list of windows (which needs no
/// permission for a program's own) and AppKit's answer to which window a press would reach. Places are in pixels of
/// the main display from its top left corner, as the input takes them, and windows are named by their number on the
/// window server.
pub(super) struct Screen {
    pixels_per_point: f64,
}

/// A window of this program on the screen, as the window server lists it.
struct Listed {
    number: u32,
    name: String,
    /// The frame, in points from the top left corner of the main display.
    frame: (f64, f64, f64, f64),
}

/// The number for `key` in `dictionary`, if it has one.
fn number_in(dictionary: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<f64> {
    let value = dictionary.objectForKey(&NSString::from_str(key))?;

    value
        .downcast::<NSNumber>()
        .ok()
        .map(|number| number.doubleValue())
}

/// The windows of this program that are on the screen, the frontmost first.
fn listed() -> Vec<Listed> {
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0) else {
        return Vec::new();
    };
    // SAFETY: a CFArray of CFDictionaries is an NSArray of NSDictionaries (they are bridged without a copy).
    let list: &NSArray<NSDictionary<NSString, AnyObject>> = unsafe {
        &*(CFRetained::as_ptr(&list).as_ptr() as *const NSArray<NSDictionary<NSString, AnyObject>>)
    };
    let process = f64::from(std::process::id());

    list.iter()
        .filter(|window| number_in(window, "kCGWindowOwnerPID") == Some(process))
        .filter_map(|window| {
            let window = &*window;
            let bounds = window.objectForKey(&NSString::from_str("kCGWindowBounds"))?;
            let bounds = bounds.downcast::<NSDictionary>().ok()?;
            // SAFETY: the bounds of a window are a dictionary of numbers by the names of their sides.
            let bounds: &NSDictionary<NSString, AnyObject> =
                unsafe { &*(Retained::as_ptr(&bounds).cast()) };
            let name = window
                .objectForKey(&NSString::from_str("kCGWindowName"))
                .and_then(|name| name.downcast::<NSString>().ok())
                .map(|name| name.to_string())
                .unwrap_or_default();

            Some(Listed {
                number: number_in(window, "kCGWindowNumber")? as u32,
                name,
                frame: (
                    number_in(bounds, "X")?,
                    number_in(bounds, "Y")?,
                    number_in(bounds, "Width")?,
                    number_in(bounds, "Height")?,
                ),
            })
        })
        .collect()
}

/// How far below the top of a window with a title bar of the system its content begins, in points.
fn title_bar_height(frame: (f64, f64, f64, f64)) -> f64 {
    let (x, y, width, height) = frame;
    let mask = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
    // SAFETY: a class method of NSWindow that computes a rectangle and touches no window, so it may be asked from the
    // thread of a test.
    let content: NSRect =
        unsafe { msg_send![NSWindow::class(), contentRectForFrameRect: rect, styleMask: mask] };

    (height - content.size.height).max(0.0)
}

impl Screen {
    pub(super) fn new() -> Result<Self, Error> {
        let mode = CGDisplayCopyDisplayMode(CGMainDisplayID());
        let pixels = CGDisplayMode::pixel_width(mode.as_deref());
        let points = CGDisplayMode::width(mode.as_deref());
        let pixels_per_point = if points > 0 && pixels > 0 {
            pixels as f64 / points as f64
        } else {
            1.0
        };

        Ok(Self { pixels_per_point })
    }

    pub(super) fn find_by_title(&self, title: &str) -> Result<Option<u32>, Error> {
        Ok(listed()
            .into_iter()
            .find(|window| window.name == title)
            .map(|window| window.number))
    }

    /// The top left corner of the content: below the title bar of a window that has one (one with a title).
    pub(super) fn origin_of(&self, number: u32) -> Result<(i32, i32), Error> {
        let window = listed()
            .into_iter()
            .find(|window| window.number == number)
            .ok_or_else(|| failed("the screen", format!("no window {number} is on it")))?;
        let (x, y, _, _) = window.frame;
        let title_bar = if window.name.is_empty() {
            0.0
        } else {
            title_bar_height(window.frame)
        };
        let pixels = |points: f64| (points * self.pixels_per_point).round() as i32;

        Ok((pixels(x), pixels(y + title_bar)))
    }

    pub(super) fn windows_on_screen(&self) -> Result<usize, Error> {
        Ok(listed().len())
    }

    /// Where the real cursor is and what is under it (its owner, name, layer and frame), for a test that
    /// failed to say why.
    pub(super) fn describe_pointer(&self) -> String {
        let at = CGEvent::location(CGEvent::new(None).as_deref());

        match self.window_under_pointer() {
            Ok(under) => format!(
                "the cursor is at {:.0}, {:.0}; the window under it is {under}: {}",
                at.x,
                at.y,
                describe_window(under)
            ),
            Err(error) => format!(
                "the cursor is at {:.0}, {:.0}; the window under it is not known: {error}",
                at.x, at.y
            ),
        }
    }

    /// The window that a press where the pointer is would reach: one that lets the pointer through is not it.
    pub(super) fn window_under_pointer(&self) -> Result<u32, Error> {
        let at = CGEvent::location(CGEvent::new(None).as_deref());
        // AppKit's places on the screen go up from the bottom of the main display.
        let height = CGDisplayBounds(CGMainDisplayID()).size.height;
        let point = NSPoint::new(at.x, height - at.y);
        // SAFETY: a class method of NSWindow that asks the window server and touches no window.
        let number: isize = unsafe {
            msg_send![NSWindow::class(), windowNumberAtPoint: point, belowWindowWithWindowNumber: 0isize]
        };

        Ok(number.max(0) as u32)
    }
}

/// The owner, name, layer and frame of a window of any program that is on the screen.
fn describe_window(number: u32) -> String {
    let Some(list) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0) else {
        return "the list of windows is not there".to_owned();
    };
    // SAFETY: a CFArray of CFDictionaries is an NSArray of NSDictionaries (they are bridged without a copy).
    let list: &NSArray<NSDictionary<NSString, AnyObject>> = unsafe {
        &*(CFRetained::as_ptr(&list).as_ptr() as *const NSArray<NSDictionary<NSString, AnyObject>>)
    };
    let text = |window: &NSDictionary<NSString, AnyObject>, key: &str| {
        window
            .objectForKey(&NSString::from_str(key))
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string())
            .unwrap_or_default()
    };

    for window in list.iter() {
        if number_in(&window, "kCGWindowNumber") != Some(f64::from(number)) {
            continue;
        }

        return format!(
            "owner {:?}, name {:?}, layer {:?}",
            text(&window, "kCGWindowOwnerName"),
            text(&window, "kCGWindowName"),
            number_in(&window, "kCGWindowLayer"),
        );
    }

    "it is not in the list of windows".to_owned()
}

pub(super) fn terminate_app() {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);

    // SAFETY: `terminate:` takes an object, which can be nil, and the app outlives the program's loop.
    unsafe {
        let _: () = objc2::msg_send![
            &*app,
            performSelector: objc2::sel!(terminate:),
            withObject: std::ptr::null_mut::<objc2::runtime::AnyObject>(),
            afterDelay: 0.0f64,
        ];
    }
}
