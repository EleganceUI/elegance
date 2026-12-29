//! The storage of an app as a value, for the threads and the programs that have no app to save for.

use super::current::system_or_own;
use super::database::{Database, DatabaseError, Schema, open_database};
use super::{AppId, KeyValueStore, SecureStorage, StorageBackend};
use elg_core::{Error, Result};
use std::fmt;
use std::sync::Arc;

/// What an app saves, on any thread and in a program that runs no app: a service, a command line tool, or a thread
/// that works beside the window.
///
/// Two with the same id are the same storage, and so is that of an app which has it: [`kv`](super::kv),
/// [`session`](super::session), [`secure`](super::secure) and [`database`](super::database::database) are the
/// shorter way to it on the UI thread. A clone costs next to nothing.
///
/// ```no_run
/// # use elg_platform::storage::Storage;
/// # fn main() -> Result<(), elg_core::Error> {
/// let storage = Storage::new("com.example.notes")?;
/// let other = storage.clone();
///
/// std::thread::spawn(move || other.kv().set("last_sync", 42));
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Storage {
    pub(super) id: AppId,
    pub(super) backend: Arc<dyn StorageBackend>,
}

impl Storage {
    /// The storage of the app with this id, which has the form that `App::id` takes: `com.example.notes`. Another is a
    /// usage error.
    ///
    /// In a test it is the `FakeStorage` of the thread that this is called on, as for what a view saves.
    pub fn new(id: &str) -> Result<Self> {
        let id = AppId::new(id)?;
        let backend = system_or_own().ok_or_else(unsupported)?;

        Ok(Self { id, backend })
    }

    /// The values that are there the next time the app runs, as [`kv`](super::kv) gives them.
    pub fn kv(&self) -> KeyValueStore {
        KeyValueStore::saved_in(Some(self.clone()))
    }

    /// The values that last as long as the program runs, as [`session`](super::session) gives them. They go when the
    /// app ends, where there is one.
    pub fn session(&self) -> KeyValueStore {
        KeyValueStore::session_in(Some(self.clone()))
    }

    /// The secrets, as [`secure`](super::secure) gives them.
    pub fn secure(&self) -> SecureStorage {
        SecureStorage::of(Some(self.clone()))
    }

    /// Opens the database `name`, as [`database`](super::database::database) does.
    pub fn database(
        &self,
        name: &str,
        schema: Schema,
    ) -> impl Future<Output = std::result::Result<Database, DatabaseError>> + use<> {
        open_database(Some(self), name, schema)
    }
}

/// Two are equal where they are the same storage, so that a `State` can have one.
impl PartialEq for Storage {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.backend, &other.backend)
    }
}

impl Eq for Storage {}

impl fmt::Debug for Storage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Storage")
            .field("id", &self.id.as_str())
            .finish_non_exhaustive()
    }
}

/// The error where a platform has no storage at all.
pub(super) fn unsupported() -> Error {
    Error::platform("the storage is not supported on this platform")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{AppStorage, KeyValues, MemoryValues, kv, session, use_storage};
    use elg_core::ErrorKind;

    #[derive(Default)]
    struct Memory {
        saved: MemoryValues,
        session: MemoryValues,
    }

    impl StorageBackend for Memory {
        fn saved(&self) -> &dyn KeyValues {
            &self.saved
        }

        fn session(&self) -> &dyn KeyValues {
            &self.session
        }
    }

    fn run_as(id: &str, backend: &Arc<Memory>) {
        use_storage(AppStorage {
            id: Some(AppId::new(id)),
            backend: Some(backend.clone()),
        });
    }

    #[test]
    fn what_another_thread_saves_is_what_the_app_with_the_id_finds() {
        run_as("com.example.notes", &Arc::default());
        kv().set("theme", "dark").unwrap();

        let storage = Storage::new("com.example.notes").unwrap();
        let worker = std::thread::spawn(move || {
            storage.kv().set("last_sync", 42).unwrap();
            storage.session().set("draft", "Hello").unwrap();

            storage.kv().get::<String>("theme")
        });

        assert_eq!(worker.join().unwrap(), Ok(Some("dark".to_owned())));
        assert_eq!(kv().get("last_sync"), Ok(Some(42)));
        assert_eq!(session().get("draft"), Ok(Some("Hello".to_owned())));
    }

    #[test]
    fn a_storage_stays_with_its_id_whatever_app_the_thread_has() {
        let shared = Arc::default();

        run_as("com.example.notes", &shared);

        let notes = Storage::new("com.Example.Notes").unwrap();
        let mail = Storage::new("com.example.mail").unwrap();

        run_as("com.example.mail", &shared);
        notes.kv().set("theme", "dark").unwrap();

        assert_eq!(mail.kv().get::<String>("theme"), Ok(None));
        assert_eq!(kv().get::<String>("theme"), Ok(None));
        assert_eq!(notes, Storage::new("com.example.notes").unwrap());
        assert_ne!(notes, mail);
    }

    #[test]
    fn an_id_of_another_form_is_a_usage_error() {
        let error = Storage::new("notes").unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Usage);
        assert!(error.message().contains("\"notes\""), "{error}");
    }
}
