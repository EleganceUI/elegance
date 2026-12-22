//! The window's `backgroundColor`, which AppKit shows where the window's layer has no frame.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSView};
use raw_window_handle::RawWindowHandle;

pub(super) fn set(window: RawWindowHandle, [r, g, b]: [u8; 3]) {
    let RawWindowHandle::AppKit(handle) = window else {
        return;
    };

    if MainThreadMarker::new().is_none() {
        return;
    }

    // SAFETY: winit's handle names a view of this window that it keeps alive, and this is the main thread.
    let Some(view) = (unsafe { Retained::<NSView>::retain(handle.ns_view.as_ptr().cast()) }) else {
        return;
    };
    let Some(window) = view.window() else {
        return;
    };
    let channel = |byte: u8| f64::from(byte) / 255.0;
    let color = NSColor::colorWithSRGBRed_green_blue_alpha(channel(r), channel(g), channel(b), 1.0);

    window.setBackgroundColor(Some(&color));
}
