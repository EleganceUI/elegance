//! Whether a window is fullscreen, as the platform last said, and what has been asked of it since.

use elg_reactive::{State, without_scope};
use std::cell::{Cell, RefCell};

/// The fullscreen state of one window. It belongs to the UI thread.
pub(crate) struct WindowFullscreen {
    /// What the platform last reported, false until it reports fullscreen.
    read: State<bool>,
    /// The latest request, until the platform reports a change or a later request replaces it.
    pending: Cell<Option<bool>>,
    /// The requests the platform has not been given yet, in the order they were made.
    outbox: RefCell<Vec<bool>>,
}

/// The state that views read belongs to no scope, so it ends with the window's state.
impl Drop for WindowFullscreen {
    fn drop(&mut self) {
        self.read.dispose();
    }
}

impl WindowFullscreen {
    pub fn new() -> Self {
        Self {
            read: without_scope(|| State::new(false)),
            pending: Cell::new(None),
            outbox: RefCell::default(),
        }
    }

    /// Whether the window is fullscreen. A read that effects and computed values depend on.
    pub fn read(&self) -> bool {
        self.read.get()
    }

    /// Asks for fullscreen, or to leave it. The platform is given every request, whatever the read
    /// says, so that one the platform refused can be made again.
    pub fn request(&self, enter: bool) {
        self.pending.set(Some(enter));
        self.outbox.borrow_mut().push(enter);
    }

    /// Asks for the opposite of the pending request, or without one of what the read says.
    pub fn toggle(&self) {
        let enter = match self.pending.get() {
            Some(pending) => !pending,
            None => !self.read.peek(),
        };

        self.request(enter);
    }

    /// The platform reported whether the window is fullscreen. A report of what the read already
    /// says is no change, and leaves a pending request pending.
    pub fn reported(&self, fullscreen: bool) {
        if fullscreen == self.read.peek() {
            return;
        }

        self.pending.set(None);
        self.read.set(fullscreen);
    }

    /// The window is gone: nothing is pending, and it is not fullscreen.
    pub fn gone(&self) {
        self.pending.set(None);
        self.outbox.borrow_mut().clear();
        self.read.set(false);
    }

    /// The requests that the platform is to be given, which are no longer kept.
    pub fn take_requests(&self) -> Vec<bool> {
        std::mem::take(&mut *self.outbox.borrow_mut())
    }

    pub fn has_requests(&self) -> bool {
        !self.outbox.borrow().is_empty()
    }
}
