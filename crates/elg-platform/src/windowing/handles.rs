//! Native window handle extraction helpers shared across `windowing`.

#[cfg(any(windows, all(target_os = "macos", feature = "webview")))]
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

/// Extracts and retains the AppKit [`NSView`](objc2_app_kit::NSView) from a winit
/// [`Window`](winit::window::Window).
#[cfg(all(target_os = "macos", feature = "webview"))]
pub(in crate::windowing) fn ns_view_of(
    window: &winit::window::Window,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSView>> {
    let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };

    // SAFETY: winit's handle names a live `NSView` owned by `window` on the main thread.
    unsafe { objc2::rc::Retained::retain(handle.ns_view.as_ptr().cast()) }
}
