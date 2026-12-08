//! What the UI thread hands the render thread, and what comes back: frames, the mailbox they travel
//! in, and the outcome of each frame; and the render thread that draws and shows them.

mod frame;
mod mailbox;
mod presenter;
mod thread;

pub use frame::{FrameOutcome, FrameResult, WindowFrame, WindowId, was_presented};
pub use mailbox::{FrameMailbox, RenderBatch};
pub use presenter::{OffscreenPresenter, Presenter, Record};
pub use thread::{
    Prepared, PresenterMaker, RenderCommand, RenderThread, START_TIMEOUT, STOP_TIMEOUT,
};
