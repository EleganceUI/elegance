//! The app: its windows, its error handler, and the loop that runs them.

mod accent;
mod app;
mod app_events;
mod attention;
mod backend;
mod clipboard;
mod closing;
mod custom_frame;
mod error;
mod facts;
#[cfg(not(target_arch = "wasm32"))]
mod fonts;
mod fullscreen;
#[cfg(feature = "hotreload")]
mod hotreload;
#[cfg(feature = "inspector")]
mod inspector;
#[cfg(not(feature = "inspector"))]
#[path = "inspector_off.rs"]
mod inspector;
#[cfg(not(target_arch = "wasm32"))]
mod native;
mod perf_overlay;
mod popup;
mod run;
mod text_input;
mod view_content;
// The app in a page, which is the one thing here that is for the web alone.
#[cfg(target_arch = "wasm32")]
mod web;
mod window;

pub use accent::system_accent_color;
pub use app::{App, AppHandle, AppKey, FrameClock};
pub use app_events::AppEvents;
pub use attention::request_attention;
pub use backend::{Backend, InlineBackend, OffscreenBackend, Shown, SurfaceBackend};
pub use closing::{CloseAnswer, CloseRequest};
pub use elg_platform::{
    ClipboardImage, GesturePhase, InputEvent, Key, Modifiers, MonitorInfo, NativeHandles,
    PointerButton, PointerSource, TitleBar, WindowMaterial, primary_modifier,
};
pub use error::AppError;
pub use run::{Step, SteppedRun};
pub use view_content::ViewContent;
pub use window::{Built, FrameRequest, WindowContent, WindowDesc, WindowHandle, faded};
