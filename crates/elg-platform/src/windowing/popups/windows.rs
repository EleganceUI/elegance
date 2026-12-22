//! Popups on Windows: owned by their parent (which keeps them above it, off the taskbar and out of Alt+Tab, and hides
//! them with it), with square corners, and never activated by a click (`WM_MOUSEACTIVATE` answered with
//! `MA_NOACTIVATE`), so the parent keeps the keyboard and the look of the active window. winit shows them without
//! activating them, as their attributes say.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_MOUSEACTIVATE, WM_NCDESTROY};
use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
use winit::window::{Window, WindowAttributes};

/// The number of the subclass: "ELGP".
const SUBCLASS: usize = 0x454c_4750;

fn hwnd(window: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };

    Some(HWND(handle.hwnd.get() as *mut std::ffi::c_void))
}

pub(super) fn attributes(attributes: WindowAttributes, parent: &Window) -> WindowAttributes {
    let attributes = crate::windowing::chrome::background::see_through(attributes)
        .with_corner_preference(CornerPreference::DoNotRound);

    match hwnd(parent) {
        Some(parent) => attributes.with_owner_window(parent.0 as isize),
        None => attributes,
    }
}

pub(super) fn made(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        // SAFETY: a window of this thread; the subclass is taken away as it ends.
        let _ = unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS, 0) };
    }
}

/// Keeps a click from activating the popup, and passes everything else on.
unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }

    if message == WM_NCDESTROY {
        // SAFETY: the subclass of this window, taken away as the window ends.
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS) };
    }

    // SAFETY: the message as it came, to the procedure that the subclass is in front of.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

pub(super) fn work_area(window: &Window) -> Option<(f32, f32, f32, f32)> {
    let hwnd = hwnd(window)?;
    let mut origin = POINT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };

    // SAFETY: a window of this thread, and structures that live for the calls.
    unsafe {
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return None;
        }

        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);

        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
    }

    let scale = window.scale_factor();
    let work = info.rcWork;
    let points = |pixels: i32| (f64::from(pixels) / scale) as f32;

    Some((
        points(work.left - origin.x),
        points(work.top - origin.y),
        points(work.right - work.left),
        points(work.bottom - work.top),
    ))
}
