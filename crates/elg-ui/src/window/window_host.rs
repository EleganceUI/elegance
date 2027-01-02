//! The window a view is in, for views that act on it: a custom title bar, whose buttons close,
//! minimize and maximize it, and are drawn dimmed while it is not active.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use elg_geometry::Rect;
use elg_platform::{NativeHandles, TitleBar};
use std::rc::Rc;

/// What a window does for the views in it. The app makes it. The reads are tracked reads: a view
/// that reads one runs again when it changes.
pub trait WindowHost {
    /// Closes the window, as its close button does.
    fn close(&self);

    fn minimize(&self);

    /// Maximizes the window, or restores it if it is maximized.
    fn toggle_maximized(&self);

    /// Brings the window to the front and requests keyboard focus.
    fn focus(&self) {}

    /// Sets the window title (or browser tab title on the Web).
    fn set_title(&self, _title: &str) {}

    fn is_maximized(&self) -> bool;

    fn is_fullscreen(&self) -> bool {
        false
    }

    /// Where the top left corner of the window's frame is on the desktop, in the units of the window
    /// system. None where it does not say.
    fn position(&self) -> Option<(i32, i32)> {
        None
    }

    /// What the window system calls the window and its display, while the window is there.
    fn native_handles(&self) -> Option<NativeHandles> {
        None
    }

    /// Whether the window has the keyboard focus.
    fn is_active(&self) -> bool;

    /// Whether external files are currently being dragged over the window.
    fn is_dragging_files(&self) -> bool {
        false
    }

    /// What the frame of the window is.
    fn title_bar(&self) -> TitleBar;

    /// Where the controls that the window system draws over the content are, in points from its top left corner. Empty
    /// where it draws none there.
    fn system_controls_frame(&self) -> Rect {
        Rect::default()
    }
}

/// The window that a view is in: a handle that does nothing for a view outside any window, and for
/// a window that has closed. Cheap to copy.
#[derive(Clone, Default)]
pub struct WindowRef(Option<Rc<dyn WindowHost>>);

impl WindowRef {
    /// A reference to the window `host` acts for.
    pub fn new(host: Rc<dyn WindowHost>) -> Self {
        Self(Some(host))
    }

    /// No window.
    pub fn none() -> Self {
        Self(None)
    }

    pub fn close(&self) {
        if let Some(host) = &self.0 {
            host.close();
        }
    }

    pub fn minimize(&self) {
        if let Some(host) = &self.0 {
            host.minimize();
        }
    }

    pub fn toggle_maximized(&self) {
        if let Some(host) = &self.0 {
            host.toggle_maximized();
        }
    }

    pub fn focus(&self) {
        if let Some(host) = &self.0 {
            host.focus();
        }
    }

    /// Sets the window title (or browser tab title on the Web). Does nothing outside a window.
    pub fn set_title(&self, title: impl AsRef<str>) {
        if let Some(host) = &self.0 {
            host.set_title(title.as_ref());
        }
    }

    /// False outside any window.
    pub fn is_maximized(&self) -> bool {
        self.0.as_ref().is_some_and(|host| host.is_maximized())
    }

    /// False outside any window.
    pub fn is_fullscreen(&self) -> bool {
        self.0.as_ref().is_some_and(|host| host.is_fullscreen())
    }

    /// Where the top left corner of the window's frame is on the desktop, in the units of the window
    /// system, to open a window there again. None where it does not say (Wayland, the web), and
    /// outside any window.
    pub fn position(&self) -> Option<(i32, i32)> {
        self.0.as_ref().and_then(|host| host.position())
    }

    /// What the window system itself calls the window and its display, to ask the system for what Elegance has no call
    /// for. None outside any window and once the window has closed; the window is destroyed only after the cleanups of
    /// its views have run. A tracked read.
    pub fn native_handles(&self) -> Option<NativeHandles> {
        self.0.as_ref().and_then(|host| host.native_handles())
    }

    /// True outside any window, so that what dims with the window is not dimmed for no reason.
    pub fn is_active(&self) -> bool {
        self.0.as_ref().is_none_or(|host| host.is_active())
    }

    /// Whether files from outside the app are currently being dragged over the window. A tracked
    /// read: views and effects that read it update when a file drag enters, leaves, is cancelled,
    /// or is dropped. False outside any window.
    pub fn is_dragging_files(&self) -> bool {
        self.0.as_ref().is_some_and(|host| host.is_dragging_files())
    }

    /// The system's frame outside any window.
    pub fn title_bar(&self) -> TitleBar {
        self.0
            .as_ref()
            .map_or(TitleBar::System, |host| host.title_bar())
    }

    /// Where the controls that the window system draws over the content of the window are, in points from its top left
    /// corner, for a title bar of the app's own to leave room for them: the traffic lights of macOS with
    /// [`TitleBar::Integrated`]. Empty where the system draws none over the content, while the window is fullscreen, and
    /// outside any window. A tracked read.
    pub fn system_controls_frame(&self) -> Rect {
        self.0
            .as_ref()
            .map_or_else(Rect::default, |host| host.system_controls_frame())
    }
}

impl std::fmt::Debug for WindowRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "WindowRef(window)"
        } else {
            "WindowRef(none)"
        })
    }
}

/// The window the views are in, set by the window.
pub struct WindowKey;

impl EnvironmentKey for WindowKey {
    type Value = WindowRef;
    const NAME: &'static str = "elg.window";

    fn default_value(_: &EnvironmentValues) -> WindowRef {
        WindowRef::none()
    }
}
