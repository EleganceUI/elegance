//! The [`Platform`] and [`Clipboard`] traits.

use super::access::AccessSnapshot;
use super::event::Event;
use super::menus::MenuEntry;
use super::window::{Window, WindowDesc, WindowId};
use crate::AccentAnswer;
use elg_core::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// What wakes the loop from another thread. Calling it makes the waiting call return with
/// [`Event::Wake`] at the latest.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Says whether the program may end now, which the window system asks and waits for.
pub type QuitQuery = Rc<dyn Fn() -> bool>;

/// The system clipboard, as plain text. It belongs to the UI thread.
pub trait Clipboard {
    /// The text on the clipboard; none where there is no text on it.
    fn text(&self) -> Result<Option<String>, Error>;

    /// Puts `text` on the clipboard.
    fn set_text(&self, text: &str) -> Result<(), Error>;
}

/// The system's windows and the events that happen to them.
///
/// There is one platform to a process, made on the thread that is the UI thread. The graphics
/// system refers to its windows and to the connection to the display by handles that own nothing,
/// so they must be ended in this order: the graphics system stops drawing in a window (and the
/// render thread, when it is stopped), then the window is destroyed, then the platform goes.
pub trait Platform {
    /// Makes a window, hidden. It is there when this returns.
    fn create_window(&mut self, desc: &WindowDesc) -> Result<WindowId, Error>;

    /// Destroys a window. Whatever draws in it must be done with it first.
    fn destroy_window(&mut self, window: WindowId);

    fn window(&self, window: WindowId) -> Option<&dyn Window>;

    /// Waits for an event, for `timeout` or for as long as it takes when there is none. `None`
    /// when the time passed first.
    fn wait_event(&mut self, timeout: Option<Duration>) -> Option<Event>;

    /// The next event if there is one, without waiting.
    fn poll_event(&mut self) -> Option<Event>;

    /// What wakes [`wait_event`](Self::wait_event) from another thread.
    fn waker(&self) -> Waker;

    /// Has the window system ask `may_quit` before it ends the program on its own account, as macOS does when the user
    /// chooses Quit in the Dock or logs out. It is asked on this thread, between turns. With none, which a run says as
    /// it ends, the program may always end. Where the system does not ask, nothing is done.
    fn ask_before_quitting(&mut self, _may_quit: Option<QuitQuery>) {}

    /// Gives the window system now what this thread gave it (an image of a window whose frames are in step,
    /// [`Window::frames_in_step`]), where it would otherwise keep it until the end of the loop's turn, by when it may
    /// have changed the window again. Not called from inside its handling of a change ([`crate::Host::frame_in_step`]),
    /// which gives both at its end. Nothing to do by default.
    fn commit_shown(&mut self) {}

    /// The system clipboard, which is the same one each time it is asked for. None where there is
    /// no clipboard.
    fn clipboard(&mut self) -> Option<Rc<dyn Clipboard>> {
        None
    }

    /// Asks for the accent colour of the system and gives it to `done` when it is known (on any
    /// thread): `None` where the system has none. A platform that has no word from the system
    /// answers `None` at once.
    fn request_accent_color(&self, done: AccentAnswer) {
        done(None);
    }

    /// Gives the screen readers of the window its tree, or what changed of it since the last: a call
    /// that no screen reader wants is ignored, and none is made before
    /// [`Event::AccessibilityRequested`].
    fn update_accessibility(&mut self, _window: WindowId, _tree: &AccessSnapshot) {}

    /// Whether the platform can host more than one top-level window at a time. Desktop backends
    /// return `true`; single-canvas backends such as the web return `false`.
    fn supports_multiple_windows(&self) -> bool {
        false
    }

    /// Whether windows can be made as popups of others: windows without a border that are placed
    /// relative to their parent, by the app (X11) or by the window system from where the app says
    /// (Wayland), and are not given the keyboard. Where they cannot, content that would be in one is
    /// drawn in the window it belongs to.
    fn supports_popups(&self) -> bool {
        false
    }

    /// Puts a popup where `frame` says, which is `(x, y, width, height)` in the logical points of
    /// its parent, relative to the part of the parent that has content. The window system may do
    /// otherwise (on Wayland it moves a popup that would be off the screen onto it); nothing says how
    /// it went.
    fn set_popup_frame(&self, _popup: WindowId, _frame: (f32, f32, f32, f32)) {}

    /// The part of the display that `window` is on that popups can use, in the logical points of
    /// the window relative to its content, as `(x, y, width, height)`. None where it is not known.
    fn usable_area(&self, _window: WindowId) -> Option<(f32, f32, f32, f32)> {
        None
    }

    /// Whether the system shows the app's menus ([`set_menus`](Self::set_menus)): where it does not, the app draws
    /// them in its windows.
    fn shows_menus(&self) -> bool {
        false
    }

    /// Shows `menus` as the menus of `window`; on a system whose menu bar is the app's and not a window's (macOS),
    /// as the app's. Where the system shows none, nothing is done.
    fn set_menus(&mut self, _window: WindowId, _menus: &[MenuEntry]) {}

    /// Whether [`wait_event`](Self::wait_event) can wait. It cannot where the host runs the loop of
    /// the program itself and calls it a turn at a time, as a page does: a thread that waited there
    /// would stop the page.
    fn can_wait(&self) -> bool {
        true
    }
}
