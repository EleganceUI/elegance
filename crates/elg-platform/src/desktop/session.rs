//! Whether an app runs, and the backend of the desktop services it runs with.

use crate::desktop::backend::DesktopBackend;
use elg_core::{check_ui_thread, throw_usage};
use std::cell::RefCell;
use std::sync::Arc;

thread_local! {
    /// The backend of the app that runs, on the UI thread.
    static SESSION: RefCell<Option<Arc<dyn DesktopBackend>>> = const { RefCell::new(None) };
}

/// Begins a run of an app on this thread, the UI thread, with `backend`.
pub fn begin_session(backend: Arc<dyn DesktopBackend>) {
    SESSION.with(|session| *session.borrow_mut() = Some(backend));
}

/// Ends the run: the callbacks that were waiting for an answer are dropped without being called.
pub fn end_session() {
    let backend = SESSION.with(|session| session.borrow_mut().take());

    crate::desktop::tray::remove_all();

    crate::desktop::callbacks::forget_all();

    if let Some(backend) = backend {
        backend.end_session();
    }
}

/// The backend of the app that runs, if one does and this is the UI thread.
pub(crate) fn try_backend() -> Option<Arc<dyn DesktopBackend>> {
    SESSION.with(|session| session.borrow().clone())
}

/// The backend of the app that runs. The desktop services are the UI thread's, and an app's:
/// otherwise this is a usage error.
#[track_caller]
pub(crate) fn backend() -> Arc<dyn DesktopBackend> {
    check_ui_thread();

    SESSION
        .with(|session| session.borrow().clone())
        .unwrap_or_else(|| {
            throw_usage("the desktop services are used on the UI thread while an App runs")
        })
}
