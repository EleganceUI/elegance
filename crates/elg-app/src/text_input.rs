//! What a window has been asked about text input, until the platform is given it.

use std::cell::RefCell;

/// One thing asked of the text input of a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TextInputRequest {
    Start {
        secure: bool,
    },
    Stop,
    Area {
        area: (f32, f32, f32, f32),
        cursor: f32,
    },
}

/// The requests the platform has not been given yet, in the order they were made. It belongs to the
/// UI thread.
#[derive(Default)]
pub(crate) struct TextInputRequests {
    queue: RefCell<Vec<TextInputRequest>>,
}

impl TextInputRequests {
    pub fn push(&self, request: TextInputRequest) {
        self.queue.borrow_mut().push(request);
    }

    pub fn take(&self) -> Vec<TextInputRequest> {
        std::mem::take(&mut *self.queue.borrow_mut())
    }

    pub fn is_empty(&self) -> bool {
        self.queue.borrow().is_empty()
    }
}
