//! The app: its windows, its error handler, and the loop that runs them.

// What the types are for, the loop, comes next.
#![allow(dead_code)]

mod backend;
mod error;
mod window;

pub use backend::{Backend, OffscreenBackend, Shown, SurfaceBackend};
pub use error::AppError;
pub use window::{Built, FrameRequest, WindowContent, WindowDesc, WindowHandle};
