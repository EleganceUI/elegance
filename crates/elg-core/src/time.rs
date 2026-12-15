//! A monotonic clock that tests and hosts can override.

use std::cell::Cell;
use std::sync::OnceLock;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[cfg(not(target_arch = "wasm32"))]
static START: OnceLock<Instant> = OnceLock::new();

/// Where the seconds come from when the host says so, which is the only way on the web.
static SOURCE: OnceLock<fn() -> f64> = OnceLock::new();

thread_local! {
    static OVERRIDE: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Seconds on a monotonic clock, counted from the first call in the process, or from where the
/// clock source counts. Returns the value set by [`set_time_override`] on this thread, if any.
pub fn seconds_now() -> f64 {
    OVERRIDE.with(Cell::get).unwrap_or_else(real_seconds)
}

/// Says where the seconds come from, for a host whose `Instant` cannot be read: a browser, where
/// `performance.now()` is the clock. It is for the process, once; false when a source was set before.
pub fn set_clock_source(source: fn() -> f64) -> bool {
    SOURCE.set(source).is_ok()
}

fn real_seconds() -> f64 {
    if let Some(source) = SOURCE.get() {
        return source();
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        START.get_or_init(Instant::now).elapsed().as_secs_f64()
    }

    // `Instant::now` panics there, and a library does not: time stands still until the host says
    // where it comes from.
    #[cfg(target_arch = "wasm32")]
    {
        0.0
    }
}

/// Makes [`seconds_now`] return a fixed time on this thread, or the real clock again with `None`.
/// Tests use it to step time by hand.
pub fn set_time_override(seconds: Option<f64>) {
    OVERRIDE.with(|cell| cell.set(seconds));
}
