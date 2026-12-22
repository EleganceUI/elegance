//! The window's background pixel, which the X server paints the window with where nothing else is drawn.

use raw_window_handle::RawWindowHandle;

use crate::windowing::popups::x11 as compositor;

pub(super) fn set(window: RawWindowHandle, rgb: [u8; 3]) {
    let window = match window {
        RawWindowHandle::Xlib(handle) => handle.window as u32,
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => return,
    };

    compositor::set_background(window, rgb);
}
