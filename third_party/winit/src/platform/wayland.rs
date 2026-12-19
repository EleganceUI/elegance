//! # Wayland
//!
//! **Note:** Windows don't appear on Wayland until you draw/present to them.
//!
//! By default, Winit loads system libraries using `dlopen`. This can be
//! disabled by disabling the `"wayland-dlopen"` cargo feature.
//!
//! ## Client-side decorations
//!
//! Winit provides client-side decorations by default, but the behaviour can
//! be controlled with the following feature flags:
//!
//! * `wayland-csd-adwaita` (default).
//! * `wayland-csd-adwaita-crossfont`.
//! * `wayland-csd-adwaita-notitle`.

use std::ffi::c_void;
use std::ptr::NonNull;

use crate::event_loop::{ActiveEventLoop, EventLoop, EventLoopBuilder};
use crate::monitor::MonitorHandle;
use crate::window::{Window, WindowAttributes, WindowId};

pub use crate::window::Theme;

/// Additional methods on [`ActiveEventLoop`] that are specific to Wayland.
pub trait ActiveEventLoopExtWayland {
    /// True if the [`ActiveEventLoop`] uses Wayland.
    fn is_wayland(&self) -> bool;

    /// (Elegance) Whether windows can be made popups of others, with
    /// [`WindowAttributesExtWayland::with_popup`]: the compositor's `xdg_wm_base` is of version 3 or
    /// later, which is what moving a popup needs. False where the loop is not Wayland.
    fn supports_popups(&self) -> bool;
}

impl ActiveEventLoopExtWayland for ActiveEventLoop {
    #[inline]
    fn is_wayland(&self) -> bool {
        self.p.is_wayland()
    }

    #[inline]
    fn supports_popups(&self) -> bool {
        self.p.supports_popups()
    }
}

/// Additional methods on [`EventLoop`] that are specific to Wayland.
pub trait EventLoopExtWayland {
    /// True if the [`EventLoop`] uses Wayland.
    fn is_wayland(&self) -> bool;

    /// (Elegance) Whether windows can be made popups of others, as
    /// [`ActiveEventLoopExtWayland::supports_popups`] says, for a loop that is not inside one of its
    /// callbacks.
    fn supports_popups(&self) -> bool;
}

impl<T: 'static> EventLoopExtWayland for EventLoop<T> {
    #[inline]
    fn is_wayland(&self) -> bool {
        self.event_loop.is_wayland()
    }

    #[inline]
    fn supports_popups(&self) -> bool {
        self.event_loop.window_target().p.supports_popups()
    }
}

/// Additional methods on [`EventLoopBuilder`] that are specific to Wayland.
pub trait EventLoopBuilderExtWayland {
    /// Force using Wayland.
    fn with_wayland(&mut self) -> &mut Self;

    /// Whether to allow the event loop to be created off of the main thread.
    ///
    /// By default, the window is only allowed to be created on the main
    /// thread, to make platform compatibility easier.
    fn with_any_thread(&mut self, any_thread: bool) -> &mut Self;
}

impl<T> EventLoopBuilderExtWayland for EventLoopBuilder<T> {
    #[inline]
    fn with_wayland(&mut self) -> &mut Self {
        self.platform_specific.forced_backend = Some(crate::platform_impl::Backend::Wayland);
        self
    }

    #[inline]
    fn with_any_thread(&mut self, any_thread: bool) -> &mut Self {
        self.platform_specific.any_thread = any_thread;
        self
    }
}

/// Additional methods on [`Window`] that are specific to Wayland.
///
/// [`Window`]: crate::window::Window
pub trait WindowExtWayland {
    /// Returns `xdg_toplevel` of the window or [`None`] if the window is X11 window.
    fn xdg_toplevel(&self) -> Option<NonNull<c_void>>;

    /// (Elegance) Puts a popup made with [`WindowAttributesExtWayland::with_popup`] at `rect`, which
    /// is of the size it will have too: the compositor moves it and answers with the size it
    /// gave it, as [`WindowEvent::Resized`](crate::event::WindowEvent::Resized). Does nothing for a
    /// window that is not a popup.
    fn set_popup_rect(&self, rect: PopupRect);
}

impl WindowExtWayland for Window {
    #[inline]
    fn xdg_toplevel(&self) -> Option<NonNull<c_void>> {
        #[allow(clippy::single_match)]
        match &self.window {
            #[cfg(x11_platform)]
            crate::platform_impl::Window::X(_) => None,
            #[cfg(wayland_platform)]
            crate::platform_impl::Window::Wayland(window) => window.xdg_toplevel(),
        }
    }

    #[inline]
    fn set_popup_rect(&self, rect: PopupRect) {
        #[allow(clippy::single_match)]
        match &self.window {
            #[cfg(x11_platform)]
            crate::platform_impl::Window::X(_) => (),
            #[cfg(wayland_platform)]
            crate::platform_impl::Window::Wayland(window) => window.set_popup_rect(rect),
        }
    }
}

/// (Elegance) Where a popup is: a rectangle in the logical points of its parent window, from the
/// top left corner of the part of the parent that has content (what is inside its decorations).
///
/// The rectangle may reach outside the parent. A popup is placed at its corner: the compositor
/// moves it onto the screen where it would be off it, and may then give it another position, but
/// not another size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopupRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Additional methods on [`WindowAttributes`] that are specific to Wayland.
pub trait WindowAttributesExtWayland {
    /// Build window with the given name.
    ///
    /// The `general` name sets an application ID, which should match the `.desktop`
    /// file distributed with your program. The `instance` is a `no-op`.
    ///
    /// For details about application ID conventions, see the
    /// [Desktop Entry Spec](https://specifications.freedesktop.org/desktop-entry-spec/desktop-entry-spec-latest.html#desktop-file-id)
    fn with_name(self, general: impl Into<String>, instance: impl Into<String>) -> Self;

    /// (Elegance) Makes the window an `xdg_popup` of the window `parent`, put at `rect`.
    ///
    /// A popup has no decorations, is above its parent, moves with it, and is given no keyboard focus
    /// (it has no grab). The parent has to be a Wayland window of this event loop that is not
    /// closed, and making the window fails where [`ActiveEventLoopExtWayland::supports_popups`] is
    /// false. A popup of a popup is the same: it is closed before the popup it belongs to. When
    /// the compositor dismisses a popup, the window gets
    /// [`WindowEvent::CloseRequested`](crate::event::WindowEvent::CloseRequested).
    ///
    /// The window's own size is `rect`'s, not `inner_size`'s.
    fn with_popup(self, parent: WindowId, rect: PopupRect) -> Self;
}

impl WindowAttributesExtWayland for WindowAttributes {
    #[inline]
    fn with_name(mut self, general: impl Into<String>, instance: impl Into<String>) -> Self {
        self.platform_specific.name =
            Some(crate::platform_impl::ApplicationName::new(general.into(), instance.into()));
        self
    }

    #[inline]
    fn with_popup(mut self, parent: WindowId, rect: PopupRect) -> Self {
        self.platform_specific.popup = Some(crate::platform_impl::PopupAttributes { parent, rect });
        self
    }
}

/// Additional methods on `MonitorHandle` that are specific to Wayland.
pub trait MonitorHandleExtWayland {
    /// Returns the inner identifier of the monitor.
    fn native_id(&self) -> u32;
}

impl MonitorHandleExtWayland for MonitorHandle {
    #[inline]
    fn native_id(&self) -> u32 {
        self.inner.native_identifier()
    }
}
