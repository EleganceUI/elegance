//! The clipboard that views read from and write to, which the window the views are in connects to the
//! system's.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use std::cell::RefCell;
use std::rc::Rc;

/// Where text is read from and put: the system clipboard of a window.
pub trait ClipboardBackend {
    /// The text on the clipboard; none where there is none.
    fn text(&self) -> Option<String>;

    fn set_text(&self, text: &str);
}

/// The clipboard of the window that the views below are in. Copies share it. It is not connected to
/// anything until the window does, and reads no text and writes nowhere until then.
#[derive(Clone, Default)]
pub struct ClipboardHandle {
    backend: Rc<RefCell<Option<Rc<dyn ClipboardBackend>>>>,
}

impl ClipboardHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Connects it to `backend`, instead of what it was connected to.
    pub fn connect(&self, backend: Rc<dyn ClipboardBackend>) {
        *self.backend.borrow_mut() = Some(backend);
    }

    pub fn is_connected(&self) -> bool {
        self.backend.borrow().is_some()
    }

    /// The text on the clipboard.
    pub fn text(&self) -> Option<String> {
        let backend = self.backend.borrow().clone()?;

        backend.text()
    }

    /// Puts `text` on the clipboard.
    pub fn set_text(&self, text: &str) {
        let backend = self.backend.borrow().clone();

        if let Some(backend) = backend {
            backend.set_text(text);
        }
    }
}

/// The clipboard of the window of the views below.
pub struct ClipboardKey;

impl EnvironmentKey for ClipboardKey {
    type Value = ClipboardHandle;

    const NAME: &'static str = "elg.clipboard";

    fn default_value(_: &EnvironmentValues) -> ClipboardHandle {
        ClipboardHandle::default()
    }
}
