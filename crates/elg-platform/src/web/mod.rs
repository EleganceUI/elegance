//! The web as a platform: a page is the window system, a canvas is a window, and the browser calls
//! the program when something happens, so the loop is run by it a turn at a time.
//!
//! What can be said without a browser is here on every target, and is tested on all of them: how the
//! keys, buttons and the wheel of the DOM are told ([`translate`]), how events are kept for the next
//! turn ([`queue`]), and when the next turn is to be run ([`plan`]).

pub mod plan;
pub mod queue;
pub mod translate;

// What talks to the browser, which only a page has.
#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(target_arch = "wasm32")]
mod init;
#[cfg(target_arch = "wasm32")]
mod listen;
#[cfg(target_arch = "wasm32")]
mod platform;
#[cfg(target_arch = "wasm32")]
mod schedule;
#[cfg(target_arch = "wasm32")]
mod shared;
#[cfg(target_arch = "wasm32")]
mod window;

#[cfg(target_arch = "wasm32")]
pub use init::{
    default_mount, explain_missing_webgpu, init, mark, mark_state, query_param, show_failure,
};
#[cfg(target_arch = "wasm32")]
pub use platform::WebPlatform;
#[cfg(target_arch = "wasm32")]
pub use schedule::Scheduler;
