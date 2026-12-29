//! Which app the thread saves for, and what keeps its values.

use super::handle::unsupported;
use super::{AppId, Storage, StorageBackend};
use elg_core::{Error, ErrorKind, Result};
use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

/// Whose values are kept, and by what.
#[derive(Clone, Default)]
pub struct AppStorage {
    /// The id of the app, none where it was given none. One that was refused is an error that every use of the
    /// storage answers with.
    pub id: Option<Result<AppId>>,
    /// What keeps the values, in place of the backend of the system.
    pub backend: Option<Arc<dyn StorageBackend>>,
}

/// An app that saves to `storage`.
impl From<Storage> for AppStorage {
    fn from(storage: Storage) -> Self {
        Self {
            id: Some(Ok(storage.id)),
            backend: Some(storage.backend),
        }
    }
}

thread_local! {
    static CURRENT: RefCell<AppStorage> = RefCell::default();
}

/// What the system has, which is one for all threads: so the values of a session are the same on each of them.
static SYSTEM: OnceLock<Option<Arc<dyn StorageBackend>>> = OnceLock::new();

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
    if let Some(backend) = system_or_own() {
        backend.end_session();
    }
}

/// The backend that was given to this thread, or that of the system.
pub(super) fn system_or_own() -> Option<Arc<dyn StorageBackend>> {
    current_storage().backend.or_else(|| {
        SYSTEM
            .get_or_init(crate::system::system_storage_backend)
            .clone()
    })
}

/// Asks the backend for the values of the app: those of `storage`, or of the app that this thread saves for.
pub(super) fn with_backend<R>(
    storage: Option<&Storage>,
    ask: impl FnOnce(&dyn StorageBackend, &AppId) -> Result<R>,
) -> Result<R> {
    if let Some(storage) = storage {
        return ask(storage.backend.as_ref(), &storage.id);
    }

    let id = current_storage().id.unwrap_or_else(|| {
        Err(Error::new(
            ErrorKind::Usage,
            "the storage needs the id of the app, which App::id(\"com.example.notes\") gives it on the UI thread; \
             another thread uses a Storage",
        ))
    })?;

    with_any_backend(|backend| ask(backend, &id))
}

/// Asks the backend for what is not kept by the id of the app.
pub(super) fn with_any_backend<R>(ask: impl FnOnce(&dyn StorageBackend) -> Result<R>) -> Result<R> {
    let backend = system_or_own().ok_or_else(unsupported)?;

    ask(backend.as_ref())
}
