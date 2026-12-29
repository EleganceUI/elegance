//! Where the values of an app are kept on a desktop: in the preferences of macOS, and in a file elsewhere. Those of the
//! session are in memory, secrets in the keychain of the system, and databases in SQLite. An app that names a folder of
//! its own has the values in a file there on macOS too, and its databases beside it.

#[cfg(windows)]
mod credentials;
mod file;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(target_os = "macos")]
mod preferences;
#[cfg(target_os = "linux")]
mod secret_service;
mod secrets;
#[cfg(feature = "database")]
mod sqlite;
mod worker;

use super::{KeyValues, MemoryValues, SecretStore, StorageBackend};
use file::FileValues;
use secrets::NativeSecrets;
use std::path::Path;
use std::sync::Arc;

#[cfg(not(target_os = "macos"))]
use file::FileValues as SavedValues;
#[cfg(target_os = "macos")]
use preferences::Preferences as SavedValues;

struct NativeStorage<Saved> {
    saved: Saved,
    session: MemoryValues,
    secrets: Arc<NativeSecrets>,
    #[cfg(feature = "database")]
    databases: sqlite::SqliteDatabases,
}

impl<Saved: KeyValues> StorageBackend for NativeStorage<Saved> {
    fn saved(&self) -> &dyn KeyValues {
        &self.saved
    }

    fn session(&self) -> &dyn KeyValues {
        &self.session
    }

    #[cfg(feature = "database")]
    fn databases(&self) -> Option<&dyn super::database::DatabaseBackend> {
        Some(&self.databases)
    }

    fn secrets(&self) -> Option<&dyn SecretStore> {
        Some(&*self.secrets)
    }

    fn in_folder(&self, folder: &Path) -> Option<Arc<dyn StorageBackend>> {
        Some(Arc::new(NativeStorage {
            saved: FileValues::in_folder(Some(folder.to_owned())),
            session: MemoryValues::default(),
            secrets: self.secrets.clone(),
            #[cfg(feature = "database")]
            databases: sqlite::SqliteDatabases::in_folder(Some(folder.to_owned())),
        }))
    }

    fn end_session(&self) {
        self.session.forget_all();
    }
}

/// The storage of this system.
pub fn backend() -> Arc<dyn StorageBackend> {
    Arc::new(NativeStorage {
        saved: SavedValues::of_user(),
        session: MemoryValues::default(),
        secrets: Arc::new(NativeSecrets::of_user()),
        #[cfg(feature = "database")]
        databases: sqlite::SqliteDatabases::of_user(),
    })
}

/// Makes the folder of an app, which only the person may look into where the system has such rights.
fn make_folder(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();

    builder.recursive(true);

    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);

    builder.create(folder)
}

#[cfg(test)]
mod tests {
    use crate::storage::{AppStorage, Storage, use_storage};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder of the test's own, which goes with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);

            Self(std::env::temp_dir().join(format!(
                "elg-storage-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }

        /// The storage of the app `id` in it, kept by the system as for an app.
        fn storage(&self, id: &str) -> Storage {
            use_storage(AppStorage::default());

            Storage::new(id).unwrap().folder(&self.0)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_values_of_an_app_are_in_its_folder_and_only_that_app_finds_them_there() {
        let (one, other) = (Folder::new(), Folder::new());

        one.storage("com.Example.Notes")
            .kv()
            .set("theme", "dark")
            .unwrap();

        assert!(one.0.join("com.example.notes/values").is_file());
        assert_eq!(
            one.storage("com.example.notes").kv().get("theme"),
            Ok(Some("dark".to_owned()))
        );

        for elsewhere in [
            one.storage("com.example.mail"),
            other.storage("com.example.notes"),
        ] {
            assert_eq!(elsewhere.kv().get::<String>("theme"), Ok(None));
        }
    }

    #[test]
    fn a_folder_has_a_session_of_its_own() {
        let folder = Folder::new();
        let storage = folder.storage("com.example.notes");

        storage.session().set("draft", "Hello").unwrap();

        assert_eq!(
            storage.clone().session().get("draft"),
            Ok(Some("Hello".to_owned()))
        );
        for other in [
            folder.storage("com.example.notes"),
            Storage::new("com.example.notes").unwrap(),
        ] {
            assert_eq!(other.session().get::<String>("draft"), Ok(None));
            assert!(other != storage);
        }
    }

    #[test]
    fn the_last_folder_counts() {
        let (one, other) = (Folder::new(), Folder::new());
        let storage = one.storage("com.example.notes").folder(&other.0);

        storage.kv().set("theme", "dark").unwrap();

        assert!(other.0.join("com.example.notes/values").is_file());
        assert!(!one.0.exists());
    }

    #[cfg(feature = "database")]
    #[test]
    fn the_databases_of_an_app_are_in_its_folder() {
        use crate::storage::answer::wait_for;
        use crate::storage::database::{Query, Record, Schema};

        let folder = Folder::new();
        let count = || {
            let schema = Schema::new(|first| first.add_table("notes", "id"));

            wait_for(async {
                let storage = folder.storage("com.example.notes");
                let notes = storage.database("notes", schema).await?;
                let count = notes.count("notes", Query::all()).await?;

                notes
                    .put("notes", Record::new().with("id", count as i64))
                    .await?;

                Ok::<u64, crate::storage::database::DatabaseError>(count)
            })
        };

        assert_eq!((count(), count()), (Ok(0), Ok(1)));
        assert!(
            folder
                .0
                .join("com.example.notes/database-notes.sqlite")
                .is_file()
        );
    }
}
