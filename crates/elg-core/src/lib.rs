//! Foundations shared by every Elegance crate: errors, logging, numeric helpers and UTF-8.

pub mod error;
pub mod log;
pub mod numeric;
pub mod utf8;

pub use error::{AppCode, Error, ErrorAction, ErrorKind, Result, throw_usage};
pub use log::{
    LogLevel, internal_error, log_error, log_internal_error, log_message, log_warning,
    recent_log_lines, set_internal_error_observer,
};
pub use numeric::{ClampedInt, clamped_cast, clamped_cast_full};
