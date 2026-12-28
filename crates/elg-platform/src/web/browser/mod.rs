//! Browser-side implementation of the web platform (`wasm32` only).

mod accessibility;
mod clipboard;
mod cookies;
#[cfg(feature = "database")]
mod database;
mod desktop;
mod dom;
mod drops;
mod given;
mod history;
mod init;
mod listen;
mod picker;
mod platform;
mod schedule;
mod secrets;
mod shared;
mod storage;
mod text_field;
mod values;
#[cfg(feature = "webview")]
mod webview;
mod window;

pub use desktop::WebDesktop;
pub use history::WebHistory;
pub use init::{
    default_mount, explain_missing_webgpu, init, mark, mark_state, query_param, show_failure,
};
pub use platform::WebPlatform;
pub use schedule::Scheduler;
pub use storage::{keep, read_kept};
pub use values::WebStorage;
