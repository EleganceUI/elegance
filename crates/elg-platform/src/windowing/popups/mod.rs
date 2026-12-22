//! What makes a window a popup of another, on each window system: no border, see-through, above its parent, and never
//! given the keyboard, which stays with the window that the popup is of (the app routes keys to the deepest popup).
//!
//! - X11 (`x11.rs`): a window that the window manager leaves alone (override-redirect), placed exactly where it is put,
//!   and that says what sort of popup it is.
//! - Wayland (`wayland.rs`): an `xdg_popup` of its parent.
//! - macOS (`macos.rs`): a window that can never be the key window, a child window of its parent once it is shown, so
//!   that it stays above it and goes with it, and with no shadow of the system's: the popup draws its own.
//! - Windows (`windows.rs`): a window owned by its parent, which keeps it above it and off the taskbar, that a click
//!   does not activate, and whose corners the system leaves square.

use crate::PopupSpec;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

pub(in crate::windowing) mod wayland;
pub(in crate::windowing) mod x11;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// Whether this window system can have popups that are windows of their own, where the platform does not say
/// otherwise (`x11::allows_popup_windows` on X11, `wayland` on Wayland).
pub(super) const SUPPORTED: bool = cfg!(any(target_os = "linux", target_os = "macos", windows));

/// What a popup of a system keeps of its own once it is made.
pub(super) struct PopupWindow {
    #[cfg(target_os = "macos")]
    system: macos::Popup,
}

/// The attributes of a popup of `parent`.
pub(super) fn attributes(
    attributes: WindowAttributes,
    popup: PopupSpec,
    parent: &Window,
    event_loop: &ActiveEventLoop,
) -> WindowAttributes {
    let attributes = attributes
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_active(false);

    #[cfg(target_os = "macos")]
    let attributes = macos::attributes(attributes);

    #[cfg(windows)]
    let attributes = windows::attributes(attributes, parent);

    #[cfg(target_os = "linux")]
    let attributes = linux_attributes(attributes, popup, event_loop);

    let _ = (popup, parent, event_loop);

    attributes
}

/// Above the other windows, and on X11 left alone by the window manager, with the sort of popup it is.
#[cfg(target_os = "linux")]
fn linux_attributes(
    attributes: WindowAttributes,
    popup: PopupSpec,
    event_loop: &ActiveEventLoop,
) -> WindowAttributes {
    use winit::platform::x11::{ActiveEventLoopExtX11, WindowAttributesExtX11, WindowType};

    let attributes = attributes.with_window_level(winit::window::WindowLevel::AlwaysOnTop);

    if !event_loop.is_x11() {
        return attributes;
    }

    let kind = if popup.tooltip {
        WindowType::Tooltip
    } else {
        WindowType::PopupMenu
    };

    attributes
        .with_override_redirect(true)
        .with_x11_window_type(vec![kind])
}

impl PopupWindow {
    /// What is done to a popup as it is made, before it is shown.
    pub(super) fn made(window: &Window, parent: &Window) -> Self {
        #[cfg(windows)]
        windows::made(window);

        let _ = (window, parent);

        Self {
            #[cfg(target_os = "macos")]
            system: macos::Popup::made(window, parent),
        }
    }

    /// What is done to a popup as it is shown.
    pub(super) fn shown(&self) {
        #[cfg(target_os = "macos")]
        self.system.shown();
    }
}

/// The part of the screen that `window` is on that windows can use, without the panels, docks and menu bars of the
/// system, in the logical points of the window relative to its content, as `(x, y, width, height)`. None where the
/// system does not say it.
pub(super) fn work_area(window: &Window) -> Option<(f32, f32, f32, f32)> {
    #[cfg(target_os = "macos")]
    return macos::work_area(window);

    #[cfg(windows)]
    return windows::work_area(window);

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window;

        None
    }
}
