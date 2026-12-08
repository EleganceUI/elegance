//! Small helpers for the process-wide state in this crate.

use std::sync::{Mutex, MutexGuard};

/// Locks `mutex`, ignoring poisoning: the state behind these locks stays consistent when a
/// task panics, because tasks run outside the locks.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
