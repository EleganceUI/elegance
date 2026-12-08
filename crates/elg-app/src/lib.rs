//! The app: its windows, its error handler, and the loop that runs them.

mod app;
mod backend;
mod error;
mod fullscreen;
mod run;
mod window;

pub use app::{App, AppHandle};
pub use backend::{Backend, OffscreenBackend, Shown, SurfaceBackend};
pub use error::AppError;
pub use window::{Built, FrameRequest, WindowContent, WindowDesc, WindowHandle};
