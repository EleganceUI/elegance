//! Input through `SendInput` of Windows, which puts it in the queue of the system as the devices do.

use super::{SyntheticKey, failed};
use crate::PointerButton;
use elg_core::Error;
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL,
    MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
    VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GetAncestor, GetCursorPos, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, SetCursorPos, SetForegroundWindow, WindowFromPoint,
};
use windows::core::BOOL;

/// The distance that one notch of the wheel is.
const WHEEL_DELTA: i32 = 120;

/// The first and second extra buttons of a mouse (Back and Forward).
const XBUTTON1: u32 = 1;
const XBUTTON2: u32 = 2;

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
            (PointerButton::Back | PointerButton::Other, true) => (MOUSEEVENTF_XDOWN, XBUTTON1),
            (PointerButton::Back | PointerButton::Other, false) => (MOUSEEVENTF_XUP, XBUTTON1),
            (PointerButton::Forward, true) => (MOUSEEVENTF_XDOWN, XBUTTON2),
            (PointerButton::Forward, false) => (MOUSEEVENTF_XUP, XBUTTON2),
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
        let Some(hwnd) = crate::windowing::handles::hwnd_from_raw(window) else {
            return Ok(());
        };

        self.virtual_key(VK_MENU, true)?;
        self.virtual_key(VK_MENU, false)?;

        // SAFETY: the handle of a window of this program, that the platform gave.
        let _ = unsafe { SetForegroundWindow(hwnd) };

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

/// What the screen shows of the windows of this program: its visible windows of the top level (a popup is one, owned
/// by the window it is a popup of), in pixels of the screen, named by their handles.
pub(super) struct Screen;

/// The handle of a window as a number, and back.
fn number_of(window: HWND) -> u32 {
    window.0 as usize as u32
}

fn window_of(number: u32) -> HWND {
    HWND(number as usize as *mut std::ffi::c_void)
}

/// The visible windows of the top level that this program has.
fn own_windows() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> BOOL {
        let mut process = 0;

        // SAFETY: a window that the system is listing, and the list of this call, which `found` points to.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));

            if process == std::process::id() && IsWindowVisible(window).as_bool() {
                (*(found.0 as *mut Vec<HWND>)).push(window);
            }
        }

        BOOL(1)
    }

    let mut found: Vec<HWND> = Vec::new();

    // SAFETY: the list lives for the call, which calls back on this thread only.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut found as *mut Vec<HWND> as isize)) };

    found
}

fn title_of(window: HWND) -> String {
    let mut title = [0u16; 512];
    // SAFETY: a window of this program, and room for the title that the call is told of.
    let length = unsafe { GetWindowTextW(window, &mut title) };

    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

impl Screen {
    pub(super) fn new() -> Result<Self, Error> {
        Ok(Self)
    }

    pub(super) fn find_by_title(&self, title: &str) -> Result<Option<u32>, Error> {
        Ok(own_windows()
            .into_iter()
            .find(|window| title_of(*window) == title)
            .map(number_of))
    }

    /// The top left corner of the content of the window.
    pub(super) fn origin_of(&self, number: u32) -> Result<(i32, i32), Error> {
        let mut origin = POINT::default();

        // SAFETY: a call of the system with a point that lives for it; a handle that names no window fails.
        if unsafe { ClientToScreen(window_of(number), &mut origin) }.as_bool() {
            Ok((origin.x, origin.y))
        } else {
            Err(failed("the screen", format!("no window {number} is on it")))
        }
    }

    pub(super) fn windows_on_screen(&self) -> Result<usize, Error> {
        Ok(own_windows().len())
    }

    /// The window of the top level that a press where the pointer is would reach: one that lets the pointer through
    /// is not it.
    pub(super) fn window_under_pointer(&self) -> Result<u32, Error> {
        let mut at = POINT::default();

        // SAFETY: calls of the system with a point that lives for them.
        unsafe {
            GetCursorPos(&mut at).map_err(|error| failed("the pointer", error))?;

            let window = GetAncestor(WindowFromPoint(at), GA_ROOT);

            Ok(number_of(window))
        }
    }
}
