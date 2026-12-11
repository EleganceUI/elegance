//! What views can read of the state of a window: whether it is maximized, and whether it is the
//! window that has the focus.

use elg_platform::TitleBar;
use elg_reactive::{State, without_scope};

/// The facts of one window, which the platform reports. They belong to the UI thread, and are states
/// that belong to no scope, so that a read in a view depends on them.
pub(crate) struct WindowFacts {
    maximized: State<bool>,
    active: State<bool>,
    title_bar: TitleBar,
}

impl Drop for WindowFacts {
    fn drop(&mut self) {
        self.maximized.dispose();
        self.active.dispose();
    }
}

impl WindowFacts {
    pub fn new(title_bar: TitleBar) -> Self {
        Self {
            maximized: without_scope(|| State::new(false)),
            active: without_scope(|| State::new(false)),
            title_bar,
        }
    }

    /// Whether the window is maximized. A read that effects and computed values depend on.
    pub fn maximized(&self) -> bool {
        self.maximized.get()
    }

    /// Whether the window has the keyboard focus: the window of the app that is in front. A tracked
    /// read.
    pub fn active(&self) -> bool {
        self.active.get()
    }

    pub fn title_bar(&self) -> TitleBar {
        self.title_bar
    }

    /// The window is gone: it is not maximized, and has no focus. Handles that outlive it read that.
    pub fn gone(&self) {
        self.maximized.set(false);
        self.active.set(false);
    }

    pub fn set_maximized(&self, maximized: bool) {
        self.maximized.set(maximized);
    }

    pub fn set_active(&self, active: bool) {
        self.active.set(active);
    }
}
