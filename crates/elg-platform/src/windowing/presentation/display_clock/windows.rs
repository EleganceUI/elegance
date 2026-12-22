//! The ticks of the display on Windows: `DwmFlush`, which returns once the desktop window manager has composed its next
//! frame, called again and again on a thread of its own. The compositor composes once for each refresh of the screen
//! it follows, so the thread ticks at that pace.

use super::Tick;
use super::thread::ThreadSource;

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmFlush() -> i32;
}

pub(super) type Source = ThreadSource;

pub(super) fn source(tick: Tick) -> Option<Source> {
    // SAFETY: `DwmFlush` takes nothing; it waits for the next composition and says how that went. It fails where
    // there is no composition, as in a session that has none.
    ThreadSource::new(|| unsafe { DwmFlush() } >= 0, tick)
}
