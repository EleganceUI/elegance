//! Hot reload: views that are in a module, a library of its own, which is built again and loaded
//! again while the app runs.
//!
//! Rust has no stable interface between two builds, so a module is only sound under a contract that
//! is checked and not proved: the app and the module are built by the same compiler against one copy
//! of the framework, which they share as a library of its own. What
//! crosses between them is described in [`abi`]; what each side checks of the other, in
//! [`Refusal`].
//!
//! This is a tool for development. A module is code that runs with the privileges of the app, and
//! nothing here makes a file that is not one of ours safe to load.

pub mod abi;
mod hash;
mod host;
mod loader;
mod refusal;
mod runner;
mod watch;

pub use hash::layout_hash;
pub use host::{
    HotReload, HotReloadOptions, HotReloadShow, HotReloadStatus, LoadFn, ModuleViews, PreviewViews,
    load_from_files, status_badge,
};
pub use loader::{LoadError, Loader, Module, ModulePreview};
pub use refusal::{Refusal, check_header};
pub use runner::{Build, BuildResult};
pub use watch::{Change, WatchOptions, Watcher};

/// The build of the framework and of the compiler that this code is from: a module is only loaded
/// by an app that has the same.
pub const BUILD_ID: u64 = include!(concat!(env!("OUT_DIR"), "/build_id.rs"));

/// What the macros of this crate name, which is not for use.
#[doc(hidden)]
pub mod __private {
    pub use elg_core::process_token;
    pub use elg_ui::{IntoView, View};
}
