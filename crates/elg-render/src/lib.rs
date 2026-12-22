//! Drawing: what the UI thread hands the render thread, and what comes back: frames, the mailbox
//! they travel in, and the outcome of each frame; and the render thread that draws and shows them.
//!
//! The two modules are what a frame is made of and what draws it:
//!
//! - [`display`]: the display list, the commands that describe a frame, and the damage between two
//!   of them;
//! - [`gpu`]: the wgpu device, the pipelines and the renderer that draw a scene.

pub mod display;
mod frame;
pub mod gpu;
mod mailbox;
mod presentation;
mod presenter;
mod thread;

pub use frame::{FrameOutcome, FrameResult, FrameTimings, WindowFrame, WindowId, was_presented};
pub use mailbox::{FrameMailbox, RenderBatch};
pub use presentation::{Call, Callback, WindowPresentation, call_presented};
pub use presenter::{OffscreenPresenter, Presenter, Record};
pub use thread::{
    Prepared, PresenterMaker, RenderCommand, RenderThread, RenderWake, START_TIMEOUT, STOP_TIMEOUT,
    StartError,
};
