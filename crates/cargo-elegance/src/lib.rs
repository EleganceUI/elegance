//! Build and serve Elegance applications for the web (`cargo elegance web`).

pub mod json;
pub mod sha256;
pub mod web;

/// The version of `cargo-elegance`, checked against the Elegance version that an app depends on.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
