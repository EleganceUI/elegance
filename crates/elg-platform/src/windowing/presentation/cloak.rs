//! Keeping a window that is on the screen from being seen, where it must be on the screen to be drawn in.
//!
//! A window is drawn in before it is seen, so that it comes up with its first frame, in the window system's animation of
//! a window that opens. Most window systems keep what is drawn in a window that is not shown (macOS, Windows), or show
//! a window only once it has a frame (Wayland). X11 keeps nothing that is drawn in a window that is not mapped: there a
//! window is mapped first, and the compositing manager is asked to draw it see-through until its frame is shown
//! (`_NET_WM_WINDOW_OPACITY`, where one runs; where none runs, the window is seen as it is mapped).

/// Whether `window` must be on the screen for what is drawn in it to be kept.
pub(in crate::windowing) fn draws_only_on_the_screen(window: &winit::window::Window) -> bool {
    matches!(
        raw_window_handle::HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()),
        Ok(raw_window_handle::RawWindowHandle::Xlib(_)
            | raw_window_handle::RawWindowHandle::Xcb(_))
    )
}

/// Keeps `window` from being seen (`cloaked`), or lets it be seen again. False where the window system cannot: what
/// the window is put on the screen with is then seen.
pub(in crate::windowing) fn set_cloaked(window: &winit::window::Window, cloaked: bool) -> bool {
    let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
        return false;
    };

    #[cfg(target_os = "linux")]
    {
        use crate::windowing::popups::x11 as compositor;
        use raw_window_handle::RawWindowHandle;

        let xid = match handle.as_raw() {
            RawWindowHandle::Xlib(handle) => handle.window as u32,
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            _ => return false,
        };

        compositor::manager_runs() == Some(true) && compositor::set_clear(xid, cloaked)
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (handle, cloaked);

        false
    }
}

/// Whether `window` is one that the window system shows only once it has a frame (Wayland), which needs no wait.
pub(in crate::windowing) fn shown_with_its_frame(window: &winit::window::Window) -> bool {
    matches!(
        raw_window_handle::HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()),
        Ok(raw_window_handle::RawWindowHandle::Wayland(_))
    )
}
