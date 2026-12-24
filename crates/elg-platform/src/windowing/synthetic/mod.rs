//! Real input, made as the system makes it for a person: a pointer that moves, buttons, the wheel and keys.
//!
//! It is for the tests of what a window is told: the platform must tell, as the same `InputEvent`s on every
//! system, what the system gives it, and only the system can make that. Each system has its way (the XTest
//! extension of an X server, `SendInput` of Windows, the events of Quartz of macOS), and they are here, in
//! Elegance, so that the tests of every system need nothing outside it: no `xdotool`, and no tool of any other
//! system. Positions are in pixels of the screen. A Wayland compositor has no way to make input from a program,
//! and there `new` says so.

use crate::PointerButton;
use elg_core::{Error, ErrorKind};
use std::time::Duration;

#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
use x11 as imp;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod imp {
    use super::*;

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

    pub(super) struct Input;

    impl Input {
        pub(super) fn new() -> Result<Self, Error> {
            Err(unsupported())
        }

        pub(super) fn move_pointer_to(&self, _: i32, _: i32) -> Result<(), Error> {
            Err(unsupported())
        }

        pub(super) fn button(&self, _: PointerButton, _: bool) -> Result<(), Error> {
            Err(unsupported())
        }

        pub(super) fn wheel(&self, _: i32) -> Result<(), Error> {
            Err(unsupported())
        }

        pub(super) fn focus(&self, _: raw_window_handle::RawWindowHandle) -> Result<(), Error> {
            Err(unsupported())
        }

        pub(super) fn key(&self, _: SyntheticKey, _: bool) -> Result<(), Error> {
            Err(unsupported())
        }
    }
}

/// A key that can be pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntheticKey {
    /// A letter, `'a'` to `'z'`, as the key that has it.
    Letter(char),
    /// A digit, 0 to 9, on the row of letters.
    Digit(u8),
    Shift,
    Escape,
    Return,
}

/// Input that the system takes for a person's.
pub struct SyntheticInput {
    inner: imp::Input,
}

impl SyntheticInput {
    /// Connects to what makes input. An error where there is none to be had (a Wayland session) or the system
    /// refuses a program to make input.
    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            inner: imp::Input::new()?,
        })
    }

    /// Moves the pointer to a place on the screen.
    pub fn move_pointer_to(&self, x: i32, y: i32) -> Result<(), Error> {
        self.inner.move_pointer_to(x, y)
    }

    /// Presses or releases a button.
    pub fn button(&self, button: PointerButton, pressed: bool) -> Result<(), Error> {
        self.inner.button(button, pressed)
    }

    /// `clicks` presses and releases of a button, `gap` apart: the clicks of one gesture when the gap is short.
    pub fn click(&self, button: PointerButton, clicks: u32, gap: Duration) -> Result<(), Error> {
        for number in 0..clicks {
            if number > 0 {
                std::thread::sleep(gap);
            }

            self.button(button, true)?;
            self.button(button, false)?;
        }

        Ok(())
    }

    /// Turns the wheel by notches: positive is down, which moves the content toward its end. macOS may turn a wheel
    /// event that a program posts round, as it does a device's where scrolling is "natural", and then the content
    /// moves toward its start: whether it does follows the devices of the Mac (one with a trackpad did, a virtual
    /// machine with none did not), not a setting that a program can read.
    pub fn wheel(&self, notches: i32) -> Result<(), Error> {
        self.inner.wheel(notches)
    }

    /// Gives a window the keyboard, where nothing else does: an X server without a window manager sends keys to the
    /// window that was given them. Where the window system has its own way (the platform asks it, as the window
    /// manager of a desktop does) nothing is done.
    pub fn focus(&self, window: raw_window_handle::RawWindowHandle) -> Result<(), Error> {
        self.inner.focus(window)
    }

    /// Presses or releases a key.
    pub fn key(&self, key: SyntheticKey, pressed: bool) -> Result<(), Error> {
        self.inner.key(key, pressed)
    }

    /// A key pressed and released; with `shift` held while it is.
    pub fn tap(&self, key: SyntheticKey, shift: bool) -> Result<(), Error> {
        if shift {
            self.key(SyntheticKey::Shift, true)?;
        }

        self.key(key, true)?;
        self.key(key, false)?;

        if shift {
            self.key(SyntheticKey::Shift, false)?;
        }

        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn unsupported() -> Error {
    Error::new(
        ErrorKind::Platform,
        "this window system does not show a program what is on its screen",
    )
}

/// An error of the system that makes input, with what was asked of it.
#[allow(dead_code)]
fn failed(what: &str, why: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::Platform, format!("{what}: {why}"))
}

/// What the screen shows of the windows on it, for the tests of popups that are windows of their own: on X11 the
/// windows of the server, named by their numbers there; on macOS and Windows the windows of this program, named by
/// their numbers on the window server and by their handles. The screen of Wayland is not shown to a program: there
/// `new` says so.
pub struct ScreenView {
    inner: imp::Screen,
}

impl ScreenView {
    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            inner: imp::Screen::new()?,
        })
    }

    /// The window that has the title, wherever it is in the tree of windows.
    pub fn find_by_title(&self, title: &str) -> Result<Option<u32>, Error> {
        self.inner.find_by_title(title)
    }

    /// Where the top left corner of the content of the window is on the screen, in pixels.
    pub fn origin_of(&self, window: u32) -> Result<(i32, i32), Error> {
        self.inner.origin_of(window)
    }

    /// How many windows are on the screen (children of the root on X11, this program's elsewhere): one more while a
    /// popup of a window of its own shows.
    pub fn windows_on_screen(&self) -> Result<usize, Error> {
        self.inner.windows_on_screen()
    }

    /// The window of the top level that a press where the pointer is would reach: one that lets the pointer through
    /// (a tooltip) is not it.
    pub fn window_under_pointer(&self) -> Result<u32, Error> {
        self.inner.window_under_pointer()
    }

    /// Where the pointer is and what is under it, in words, for a test that says why it failed.
    pub fn describe_pointer(&self) -> String {
        #[cfg(target_os = "macos")]
        {
            self.inner.describe_pointer()
        }

        #[cfg(not(target_os = "macos"))]
        {
            format!(
                "the window under the pointer is {:?}",
                self.window_under_pointer()
            )
        }
    }
}

/// Tells AppKit to end this program, as Quit in the Dock does, once what runs now has returned.
#[cfg(target_os = "macos")]
pub fn terminate_app() {
    macos::terminate_app();
}
