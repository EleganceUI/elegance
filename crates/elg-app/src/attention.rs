//! Asking for the person's attention, as the Dock icon bounces or the taskbar button flashes.

use std::cell::Cell;

thread_local! {
    /// What an app asked since the platform was last given it: whether critical.
    static ASKED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Asks for the person's attention while the app is in the background: the Dock icon bounces (once,
/// or until the app is active when `critical`), or the taskbar button flashes. Nothing happens while
/// the app is in front. Asking more than once before the platform is given it is asking once, and
/// critical if any was.
///
/// Panics with a usage error off the UI thread and when no app runs.
#[track_caller]
pub fn request_attention(critical: bool) {
    elg_core::check_ui_thread();

    if !crate::run::running() {
        elg_core::throw_usage("request_attention(): no App is running");
    }

    ASKED.with(|asked| asked.set(Some(asked.get().unwrap_or(false) || critical)));
}

/// Whether an attention request is waiting to be handed to the platform.
pub(crate) fn has_pending() -> bool {
    ASKED.with(|asked| asked.get().is_some())
}

/// What was asked, and so no longer.
pub(crate) fn take() -> Option<bool> {
    ASKED.with(Cell::take)
}
