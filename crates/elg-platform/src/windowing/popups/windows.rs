//! Popups on Windows: owned by their parent (which keeps them above it, off the taskbar and out of Alt+Tab, and hides
//! them with it), with square corners, and never activated by a click (`WM_MOUSEACTIVATE` answered with
//! `MA_NOACTIVATE`), so the parent keeps the keyboard and the look of the active window. winit shows them without
//! activating them, as their attributes say.

use crate::windowing::handles::hwnd_of;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_MOUSEACTIVATE, WM_NCDESTROY};
use windows::core::BOOL;
use winit::platform::windows::{CornerPreference, WindowAttributesExtWindows};
use winit::window::{Window, WindowAttributes};

/// The number of the subclass: "ELGP".
const SUBCLASS: usize = 0x454c_4750;

pub(super) fn attributes(attributes: WindowAttributes, parent: &Window) -> WindowAttributes {
    let attributes = crate::windowing::chrome::background::see_through(attributes)
        .with_corner_preference(CornerPreference::DoNotRound);

    match hwnd_of(parent) {
        Some(parent) => attributes.with_owner_window(parent.0 as isize),
        None => attributes,
    }
}

pub(super) fn made(window: &Window) {
    if let Some(hwnd) = hwnd_of(window) {
        // Disable DWM's top-level show/hide fade-and-scale animation so context menus, submenus,
        // popovers, and tooltips appear and dismiss immediately (and Elegance's own motion takes
        // over when configured).
        let disabled = BOOL::from(true);

        // SAFETY: `hwnd` is a live window of this thread; `disabled` is a valid 4-byte Win32 BOOL
        // for `DWMWA_TRANSITIONS_FORCEDISABLED`, and the subclass is removed on `WM_NCDESTROY`.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                std::ptr::from_ref(&disabled).cast(),
                size_of::<BOOL>() as u32,
            );
            let _ = SetWindowSubclass(hwnd, Some(subclass), SUBCLASS, 0);
        }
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
    // Never unwind across a Win32 subclass FFI boundary.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if message == WM_MOUSEACTIVATE {
            return LRESULT(MA_NOACTIVATE as isize);
        }

        if message == WM_NCDESTROY {
            // SAFETY: the subclass of this window, taken away as the window ends.
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS) };
        }

        // SAFETY: the message as it came, to the procedure that the subclass is in front of.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }))
    .unwrap_or(LRESULT(0))
}

pub(super) fn work_area(window: &Window) -> Option<(f32, f32, f32, f32)> {
    let hwnd = hwnd_of(window)?;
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
