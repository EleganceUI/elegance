//! Native window handle extraction helpers shared across `windowing`.

#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(windows)]
use windows::Win32::Foundation::HWND;

/// Extracts a Win32 [`HWND`] from a `RawWindowHandle`.
#[cfg(windows)]
pub(in crate::windowing) fn hwnd_from_raw(raw: RawWindowHandle) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = raw else {
        return None;
    };

    Some(HWND(handle.hwnd.get() as *mut std::ffi::c_void))
}

/// Extracts a Win32 [`HWND`] from a winit [`Window`](winit::window::Window).
#[cfg(windows)]
pub(in crate::windowing) fn hwnd_of(window: &winit::window::Window) -> Option<HWND> {
    hwnd_from_raw(window.window_handle().ok()?.as_raw())
}
