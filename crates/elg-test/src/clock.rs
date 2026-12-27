//! A thread-local test clock that controls both `elg_core::seconds_now` and
//! `elg_animation::frame_time`, restoring the previous clock state when dropped.

use std::cell::Cell;

thread_local! {
    static CURRENT_OVERRIDE: Cell<Option<f64>> = const { Cell::new(None) };
}

/// Time that stands still until a test moves it.
///
/// While alive, [`elg_core::seconds_now`] and [`elg_animation::frame_time`] report the controlled
/// timestamp on the current thread. Dropping the clock restores whatever override and frame time
/// were active before it was created.
pub struct TestClock {
    previous_override: Option<f64>,
    previous_frame_time: f64,
}

impl TestClock {
    /// Starts a paused clock at 1000.0 seconds.
    pub fn start() -> Self {
        Self::at(1000.0)
    }

    /// Starts a paused clock at `seconds`. Non-finite values fall back to `0.0`.
    pub fn at(seconds: f64) -> Self {
        let start = if seconds.is_finite() { seconds } else { 0.0 };
        let previous_override = CURRENT_OVERRIDE.with(|slot| slot.replace(Some(start)));
        let previous_frame_time = elg_animation::frame_time();

        elg_core::set_time_override(Some(start));
        elg_animation::set_frame_time(start);

        Self {
            previous_override,
            previous_frame_time,
        }
    }

    /// The current time on this thread, in seconds.
    pub fn now(&self) -> f64 {
        elg_core::seconds_now()
    }

    /// Moves the clock to `seconds`. Non-finite values are ignored.
    pub fn set(&self, seconds: f64) {
        if !seconds.is_finite() {
            return;
        }

        CURRENT_OVERRIDE.with(|slot| slot.set(Some(seconds)));
        elg_core::set_time_override(Some(seconds));
        elg_animation::set_frame_time(seconds);
    }

    /// Advances the clock forward by `seconds`. Negative or non-finite values are ignored.
    pub fn advance(&self, seconds: f64) {
        if !seconds.is_finite() || seconds < 0.0 {
            return;
        }

        let next = self.now() + seconds;

        self.set(next);
    }
}

impl Drop for TestClock {
    fn drop(&mut self) {
        let previous = self.previous_override;
        let frame_time = self.previous_frame_time;

        let _ = CURRENT_OVERRIDE.try_with(|slot| slot.set(previous));
        elg_core::set_time_override(previous);
        elg_animation::set_frame_time(frame_time);
    }
}
