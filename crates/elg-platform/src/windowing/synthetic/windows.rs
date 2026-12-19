//! Input through `SendInput` of Windows, which puts it in the queue of the system as the devices do.

use super::{SyntheticKey, failed, unsupported};
use crate::PointerButton;
use elg_core::Error;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL,
    MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
    VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{SetCursorPos, SetForegroundWindow};

/// The distance that one notch of the wheel is.
const WHEEL_DELTA: i32 = 120;

/// The first of the extra buttons of a mouse.
const XBUTTON1: u32 = 1;

pub(super) struct Input;

impl Input {
    pub(super) fn new() -> Result<Self, Error> {
        Ok(Self)
    }

    pub(super) fn move_pointer_to(&self, x: i32, y: i32) -> Result<(), Error> {
        // SAFETY: a call of the system that takes two numbers.
        unsafe { SetCursorPos(x, y) }.map_err(|error| failed("the pointer", error))
    }

    fn send(&self, input: INPUT) -> Result<(), Error> {
        // SAFETY: one input, that was made here, and the size of its type.
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };

        match sent {
            1 => Ok(()),
            _ => Err(failed("input", std::io::Error::last_os_error())),
        }
    }

    fn mouse(&self, flags: MOUSE_EVENT_FLAGS, data: u32) -> Result<(), Error> {
        self.send(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
    }

    pub(super) fn button(&self, button: PointerButton, pressed: bool) -> Result<(), Error> {
        let (flags, data) = match (button, pressed) {
            (PointerButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (PointerButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
            (PointerButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (PointerButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (PointerButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (PointerButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (PointerButton::Other, true) => (MOUSEEVENTF_XDOWN, XBUTTON1),
            (PointerButton::Other, false) => (MOUSEEVENTF_XUP, XBUTTON1),
        };

        self.mouse(flags, data)
    }

    pub(super) fn wheel(&self, notches: i32) -> Result<(), Error> {
        // A positive distance is away from the person, which is up: down is negative.
        let delta = notches.saturating_mul(-WHEEL_DELTA);

        self.mouse(MOUSEEVENTF_WHEEL, delta as u32)
    }

    /// Windows lets a program take the foreground only when it has had input lately: a tap of Alt that this
    /// program makes counts as that, and the window is then asked for the foreground, where the platform's own
    /// request may have been refused.
    pub(super) fn focus(&self, window: raw_window_handle::RawWindowHandle) -> Result<(), Error> {
        let raw_window_handle::RawWindowHandle::Win32(handle) = window else {
            return Ok(());
        };

        self.virtual_key(VK_MENU, true)?;
        self.virtual_key(VK_MENU, false)?;

        // SAFETY: the handle of a window of this program, that the platform gave.
        let _ = unsafe { SetForegroundWindow(HWND(handle.hwnd.get() as *mut std::ffi::c_void)) };

        Ok(())
    }

    pub(super) fn key(&self, key: SyntheticKey, pressed: bool) -> Result<(), Error> {
        let virtual_key = match key {
            SyntheticKey::Letter(letter) => {
                VIRTUAL_KEY(u16::from(letter.to_ascii_uppercase() as u8))
            }
            SyntheticKey::Digit(digit) => VIRTUAL_KEY(0x30 + u16::from(digit.min(9))),
            SyntheticKey::Shift => VK_SHIFT,
            SyntheticKey::Escape => VK_ESCAPE,
            SyntheticKey::Return => VK_RETURN,
        };

        self.virtual_key(virtual_key, pressed)
    }

    fn virtual_key(&self, virtual_key: VIRTUAL_KEY, pressed: bool) -> Result<(), Error> {
        // The scan code is given as well as the key: the window is told of the key that was pressed by it.
        // SAFETY: a call of the system that takes two numbers.
        let scan = unsafe { MapVirtualKeyW(u32::from(virtual_key.0), MAPVK_VK_TO_VSC) } as u16;
        let flags = if pressed {
            Default::default()
        } else {
            KEYEVENTF_KEYUP
        };

        self.send(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: virtual_key,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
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
