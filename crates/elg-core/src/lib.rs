//! Foundations shared by every Elegance crate: errors, logging, numeric helpers, days, UTF-8, and the
//! UI-thread plumbing (task queue and app-error reporting).

// Where a panic can be caught, errors from app code are reported by catching it. WebAssembly has no
// unwinding on stable Rust: there a panic ends the program, and the web platform logs it first.
#[cfg(all(panic = "abort", not(target_arch = "wasm32")))]
compile_error!(
    "Elegance reports errors from app code by catching panics; build with panic = \"unwind\""
);

pub mod app_errors;
pub mod cache_folder;
pub mod date;
pub mod disk_cache;
pub mod dot;
pub mod error;
pub mod log;
pub mod numeric;
pub mod os;
pub mod process;
pub mod profile;
#[cfg(feature = "puffin")]
pub mod profile_puffin;
#[cfg(not(target_arch = "wasm32"))]
pub mod profile_summary;
mod sync;
pub mod threads;
pub mod time;
pub mod ui_tasks;
pub mod ui_thread;
pub mod utf8;

pub use app_errors::{
    AppException, OutOfMemory, app_frame_ended, begin_app_errors, end_app_errors,
    handle_app_errors, has_app_errors, report_app_exception, reporting_app_errors, run_app_code,
};
pub use date::{Date, ParseDateError, Weekday, set_today_override, set_today_source};
pub use error::{AppCode, Error, ErrorAction, ErrorKind, Result, throw_usage};
pub use log::{
    LogLevel, internal_error, log_error, log_internal_error, log_message, log_warning,
    recent_log_lines, set_internal_error_observer, set_log_sink,
};
pub use numeric::{ClampedInt, Number, clamped_cast, clamped_cast_full};
pub use os::Os;
pub use process::process_token;
pub use threads::{StackThread, ThreadSetup, set_thread_setup_hooks};
pub use time::{seconds_now, set_clock_source, set_time_override};
pub use ui_tasks::post_to_ui_thread;
pub use ui_thread::{check_ui_thread, is_ui_thread, set_ui_thread};
