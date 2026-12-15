//! Logging to stderr with a short in-memory history for crash reports.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

/// How many lines [`recent_log_lines`] keeps.
const HISTORY_SIZE: usize = 200;

/// The severity of a log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// Detail for developers. Dropped in release builds.
    Debug,
    /// Normal events.
    Info,
    /// Something unexpected that Elegance recovered from.
    Warning,
    /// Something failed.
    Error,
}

impl LogLevel {
    fn name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

static HISTORY: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static SINK: OnceLock<fn(LogLevel, &str)> = OnceLock::new();
static INTERNAL_ERROR_OBSERVER: Mutex<Option<fn(&str)>> = Mutex::new(None);

/// Says where log lines go instead of stderr, for a host that has no stderr to read: the console of
/// a browser. The function is given the level and the message, and the history keeps the line as
/// before. It is for the process, once; false when a sink was set before.
pub fn set_log_sink(sink: fn(LogLevel, &str)) -> bool {
    SINK.set(sink).is_ok()
}

/// Writes `message` to stderr as `[elg:<level>] <message>` (or to the sink, if there is one) and
/// remembers it.
pub fn log_message(level: LogLevel, message: &str) {
    if level == LogLevel::Debug && !cfg!(debug_assertions) {
        return;
    }
    let line = format!("[elg:{}] {message}", level.name());

    {
        let mut history = HISTORY.lock().unwrap_or_else(|e| e.into_inner());

        if history.len() == HISTORY_SIZE {
            history.pop_front();
        }

        history.push_back(line.clone());
    }

    // Outside the lock: a sink may log, and must not wait for itself.
    match SINK.get() {
        Some(sink) => sink(level, &line),
        None => eprintln!("{line}"),
    }
}

/// Logs at [`LogLevel::Warning`].
pub fn log_warning(message: &str) {
    log_message(LogLevel::Warning, message);
}

/// Logs at [`LogLevel::Error`].
pub fn log_error(message: &str) {
    log_message(LogLevel::Error, message);
}

/// The most recent log lines, oldest first.
pub fn recent_log_lines() -> Vec<String> {
    HISTORY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}

/// Installs a function that hears every internal error before it is logged, and returns the
/// one it replaces. Tests use it to fail the running test.
pub fn set_internal_error_observer(observer: Option<fn(&str)>) -> Option<fn(&str)> {
    std::mem::replace(
        &mut *INTERNAL_ERROR_OBSERVER
            .lock()
            .unwrap_or_else(|e| e.into_inner()),
        observer,
    )
}

/// Reports a bug inside Elegance: tells the observer, if any, and logs at error level.
pub fn log_internal_error(message: &str) {
    let observer = *INTERNAL_ERROR_OBSERVER
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(observer) = observer {
        observer(message);
    }
    log_error(&format!("internal error: {message}"));
}

/// Reports a bug inside Elegance and panics. Never use it for mistakes in app code.
#[track_caller]
pub fn internal_error(message: &str) -> ! {
    log_internal_error(message);
    panic!("internal error: {message}");
}
