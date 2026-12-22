//! A source of ticks that is a thread of its own which waits for each refresh of the display with a call of the
//! system, and ticks after each; while no window waits for a tick, it waits for one to. The systems whose source is a
//! wait (Windows' `DwmFlush`, X11's Present) give only the wait.

use super::Tick;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

/// How long the thread waits between ticks where the wait of the system fails: a refresh of a screen of 60 Hz.
const WITHOUT_REFRESH: Duration = Duration::from_micros(16_667);

/// What the thread is told.
#[derive(Default)]
struct State {
    running: bool,
    ended: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

/// The thread that ticks, and what it is told by.
pub(super) struct ThreadSource {
    shared: Arc<Shared>,
}

impl ThreadSource {
    /// Starts the thread, which calls `wait` (true when a refresh came, false when the system could not tell) and
    /// then `tick`, again and again while it runs. None where a thread cannot be made.
    pub(super) fn new(wait: impl FnMut() -> bool + Send + 'static, tick: Tick) -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let told = shared.clone();

        std::thread::Builder::new()
            .name("Elegance display clock".into())
            .spawn(move || run(&told, wait, &tick))
            .ok()?;

        Some(Self { shared })
    }

    pub(super) fn start(&self) {
        self.tell(|state| state.running = true);
    }

    pub(super) fn stop(&self) {
        self.tell(|state| state.running = false);
    }

    fn tell(&self, change: impl FnOnce(&mut State)) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);

        change(&mut state);
        self.shared.changed.notify_all();
    }
}

impl Drop for ThreadSource {
    /// The thread ends after the wait it is in, if any; it is not waited for.
    fn drop(&mut self) {
        self.tell(|state| state.ended = true);
    }
}

fn run(shared: &Shared, mut wait: impl FnMut() -> bool, tick: &Tick) {
    loop {
        {
            let state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
            let state = shared
                .changed
                .wait_while(state, |state| !state.running && !state.ended)
                .unwrap_or_else(PoisonError::into_inner);

            if state.ended {
                return;
            }
        }

        // Nothing unwinds out of the thread.
        let refreshed = catch_unwind(AssertUnwindSafe(&mut wait)).unwrap_or(false);

        if !refreshed {
            std::thread::sleep(WITHOUT_REFRESH);
        }

        let _ = catch_unwind(AssertUnwindSafe(tick));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Instant;

    #[test]
    fn it_ticks_after_each_wait_only_while_it_runs() {
        let ticks = Arc::new(AtomicU32::new(0));
        let counted = ticks.clone();
        let source = ThreadSource::new(
            || {
                std::thread::sleep(Duration::from_millis(2));

                true
            },
            Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        )
        .unwrap();

        std::thread::sleep(Duration::from_millis(30));

        assert_eq!(ticks.load(Ordering::SeqCst), 0, "it was not started");

        source.start();

        let started = Instant::now();

        while ticks.load(Ordering::SeqCst) < 3 && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }

        source.stop();
        std::thread::sleep(Duration::from_millis(20));

        let stopped = ticks.load(Ordering::SeqCst);

        std::thread::sleep(Duration::from_millis(30));

        assert!(stopped >= 3);
        assert_eq!(ticks.load(Ordering::SeqCst), stopped, "it stopped");
    }
}
