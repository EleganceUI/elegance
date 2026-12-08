//! Which thread is the UI thread.

use crate::{sync::lock, throw_usage};
use std::sync::Mutex;
use std::thread::{self, ThreadId};

static UI_THREAD: Mutex<Option<ThreadId>> = Mutex::new(None);

/// Pins the UI thread while an app runs, or unpins it with `None`.
///
/// While no thread is pinned, any thread counts as the UI thread, which lets tests build views
/// without an app.
pub fn set_ui_thread(thread: Option<ThreadId>) {
    *lock(&UI_THREAD) = thread;
}

/// Whether the calling thread may use UI-thread objects.
pub fn is_ui_thread() -> bool {
    lock(&UI_THREAD).is_none_or(|ui| ui == thread::current().id())
}

/// Panics with a usage error unless [`is_ui_thread`].
#[track_caller]
pub fn check_ui_thread() {
    if !is_ui_thread() {
        throw_usage("this must be called on the UI thread");
    }
}
