//! Which app the thread saves for, and what keeps its values.

use super::{AppId, StorageBackend};
use elg_core::{Error, ErrorKind, Result};
use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

/// Whose values are kept, and by what.
#[derive(Clone, Default)]
pub struct AppStorage {
    /// The id of the app, none where it was given none. One that was refused is an error that every use of the
    /// storage answers with.
    pub id: Option<Result<AppId>>,
    /// What keeps the values, in place of the backend of the system.
    pub backend: Option<Arc<dyn StorageBackend>>,
}

thread_local! {
    static CURRENT: RefCell<AppStorage> = RefCell::default();
    static SYSTEM: OnceCell<Option<Arc<dyn StorageBackend>>> = const { OnceCell::new() };
}

/// Makes `storage` the one that this thread uses from now on.
pub fn use_storage(storage: AppStorage) {
    // Dropped outside the borrow: a backend is a test's own code.
    let before = CURRENT.with(|current| current.replace(storage));

    drop(before);
}

/// The storage that this thread uses.
pub fn current_storage() -> AppStorage {
    CURRENT.with(|current| current.borrow().clone())
}

/// Ends the run of the app: the values of its session go, where no tab keeps them. What it saved can be used after
/// the run as before it.
pub fn end_session() {
    if let Some(backend) = backend_of(&current_storage()) {
        backend.end_session();
    }
}

fn backend_of(storage: &AppStorage) -> Option<Arc<dyn StorageBackend>> {
    storage.backend.clone().or_else(|| {
        SYSTEM.with(|system| {
            system
                .get_or_init(crate::system::system_storage_backend)
                .clone()
        })
    })
}

/// Asks the backend for the values of the app.
pub(super) fn with_backend<R>(
    ask: impl FnOnce(&dyn StorageBackend, &AppId) -> Result<R>,
) -> Result<R> {
    let id = current_storage().id.unwrap_or_else(|| {
        Err(Error::new(
            ErrorKind::Usage,
            "the storage needs the id of the app, which App::id(\"com.example.notes\") gives it, and is used on the \
             UI thread",
        ))
    })?;

    with_any_backend(|backend| ask(backend, &id))
}

/// Asks the backend for what is not kept by the id of the app.
pub(super) fn with_any_backend<R>(ask: impl FnOnce(&dyn StorageBackend) -> Result<R>) -> Result<R> {
    let backend = backend_of(&current_storage()).ok_or_else(|| {
        Error::new(
            ErrorKind::Platform,
            "the storage is not supported on this platform",
        )
    })?;

    ask(backend.as_ref())
}
