//! A thread-local test clock that controls both `elg_core::seconds_now` and
//! `elg_animation::frame_time`, restoring the previous clock state when dropped.

use elg_core::Date;
use std::cell::Cell;

thread_local! {
    static CURRENT_OVERRIDE: Cell<Option<f64>> = const { Cell::new(None) };
    static CURRENT_DATE: Cell<Option<Date>> = const { Cell::new(None) };
    static RUNNING: Cell<Option<Running>> = const { Cell::new(None) };
    static NEXT_NUMBER: Cell<u64> = const { Cell::new(0) };
}

/// Which [`TestClock`] says what time it is on this thread.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Running {
    pub(crate) number: u64,
    /// What it said when it became the one that does.
    pub(crate) since: f64,
}

/// The [`TestClock`] of this thread; none where the time is the real one.
pub(crate) fn running() -> Option<Running> {
    RUNNING.with(Cell::get)
}

/// Time that stands still until a test moves it.
///
/// While alive, [`elg_core::seconds_now`] and [`elg_animation::frame_time`] report the controlled
/// timestamp on the current thread. Dropping the clock restores whatever override and frame time
/// were active before it was created.
pub struct TestClock {
    previous_override: Option<f64>,
    previous_running: Option<Running>,
    previous_frame_time: f64,
    previous_date: Option<Date>,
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
        let number = NEXT_NUMBER.with(|next| next.replace(next.get() + 1));
        let previous_running = RUNNING.with(|slot| {
            slot.replace(Some(Running {
                number,
                since: start,
            }))
        });

        elg_core::set_time_override(Some(start));
        elg_animation::set_frame_time(start);

        Self {
            previous_override,
            previous_running,
            previous_frame_time,
            previous_date: CURRENT_DATE.with(Cell::get),
        }
    }

    /// Makes [`Date::today`] this day on the current thread, until the clock is dropped. The clock does not move it.
    pub fn set_today(&self, date: Date) {
        CURRENT_DATE.with(|slot| slot.set(Some(date)));
        elg_core::set_today_override(Some(date));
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
        let running = self
            .previous_running
            .zip(previous)
            .map(|(clock, since)| Running { since, ..clock });

        let _ = CURRENT_OVERRIDE.try_with(|slot| slot.set(previous));
        let _ = RUNNING.try_with(|slot| slot.set(running));
        elg_core::set_time_override(previous);
        elg_animation::set_frame_time(frame_time);

        let _ = CURRENT_DATE.try_with(|slot| slot.set(self.previous_date));
        elg_core::set_today_override(self.previous_date);
    }
}
