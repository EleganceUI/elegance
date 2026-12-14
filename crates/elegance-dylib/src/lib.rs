//! The framework as a library of its own, for hot reload.
//!
//! A module of views is a library that an app loads while it runs, and what the two share, the state of
//! the reactive runtime, the clocks, the types that views are made of, and the panics that cross from
//! one to the other, must be one copy. Rust has no stable interface to share it by, so the framework is
//! linked dynamically: the app and each module depend on this crate and name it
//! (`extern crate elegance_dylib;`), and rustc then takes the crates inside it from this library and
//! not a copy of each. Everything is built by the same compiler from the same sources, which
//! `elg_hot_reload` checks when a module is loaded.
//!
//! Only development uses this: the library is large (all of the framework), and the symbols it
//! exports are those of every crate in it.

pub use elegance::*;
pub use elg_hot_reload;
