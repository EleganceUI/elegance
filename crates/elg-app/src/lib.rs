//! The app: its windows, its error handler, and the loop that runs them.

mod app;
mod backend;
mod error;
mod fonts;
mod fullscreen;
mod popup;
mod run;
mod text_input;
mod view_content;
mod window;

pub use app::{App, AppHandle};
pub use backend::{Backend, OffscreenBackend, Shown, SurfaceBackend};
pub use elg_platform::{GesturePhase, InputEvent, Key, Modifiers, PointerButton, primary_modifier};
pub use error::AppError;
pub use view_content::ViewContent;
pub use window::{Built, FrameRequest, WindowContent, WindowDesc, WindowHandle};
