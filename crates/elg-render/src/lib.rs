//! What the UI thread hands the render thread, and what comes back: frames, the mailbox they travel
//! in, and the outcome of each frame.

mod frame;
mod mailbox;

pub use frame::{FrameOutcome, FrameResult, WindowFrame, WindowId, was_presented};
pub use mailbox::{FrameMailbox, RenderBatch};
