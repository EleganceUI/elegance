//! A window that the compositing manager of the X server draws fully see-through. Where none runs, nothing composes
//! the screen, and a window is seen as it is drawn.

use raw_window_handle::RawWindowHandle;

use super::super::compositor;

pub(super) fn set_cloaked(window: RawWindowHandle, cloaked: bool) -> bool {
    let window = match window {
        RawWindowHandle::Xlib(handle) => handle.window as u32,
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => return false,
    };

    compositor::manager_runs() == Some(true) && compositor::set_clear(window, cloaked)
}
