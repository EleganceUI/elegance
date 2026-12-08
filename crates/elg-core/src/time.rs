//! A monotonic clock that tests and hosts can override.

use std::cell::Cell;
use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();

thread_local! {
    static OVERRIDE: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Seconds on a monotonic clock, counted from the first call in the process. Returns the value
/// set by [`set_time_override`] on this thread, if any.
pub fn seconds_now() -> f64 {
    OVERRIDE
        .with(Cell::get)
        .unwrap_or_else(|| START.get_or_init(Instant::now).elapsed().as_secs_f64())
}

/// Makes [`seconds_now`] return a fixed time on this thread, or the real clock again with `None`.
/// Tests use it to step time by hand.
pub fn set_time_override(seconds: Option<f64>) {
    OVERRIDE.with(|cell| cell.set(seconds));
}
