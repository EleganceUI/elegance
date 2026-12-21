//! The ticks of the display on Windows: `DwmFlush`, which returns once the desktop window manager has composed its next
//! frame, called again and again on a thread of its own. The compositor composes once for each refresh of the screen
//! it follows, so the thread ticks at that pace. While no window waits for a tick, the thread waits for one to.

use super::Tick;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmFlush() -> i32;
}

/// How long the thread waits between ticks where `DwmFlush` fails (no composition, as in a session that has none): a
/// refresh of a screen of 60 Hz.
const WITHOUT_COMPOSITION: Duration = Duration::from_micros(16_667);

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
pub(super) struct Source {
    shared: Arc<Shared>,
}

impl Source {
    pub(super) fn new(tick: Tick) -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let told = shared.clone();

        std::thread::Builder::new()
            .name("Elegance display clock".into())
            .spawn(move || run(&told, &tick))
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

impl Drop for Source {
    /// The thread ends after the flush it is in, if any; it is not waited for.
    fn drop(&mut self) {
        self.tell(|state| state.ended = true);
    }
}

fn run(shared: &Shared, tick: &Tick) {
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

        // SAFETY: `DwmFlush` takes nothing; it waits for the next composition and says how that went.
        let composed = unsafe { DwmFlush() } >= 0;

        if !composed {
            std::thread::sleep(WITHOUT_COMPOSITION);
        }

        // Nothing unwinds out of the thread.
        let _ = catch_unwind(AssertUnwindSafe(tick));
    }
}
