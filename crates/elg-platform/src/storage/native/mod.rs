//! Where the values of an app are kept on a desktop: in the preferences of macOS, and in a file elsewhere. Those of the
//! session are in memory, secrets in the keychain of the system, and databases in SQLite.

#[cfg(windows)]
mod credentials;
#[cfg(any(test, not(target_os = "macos")))]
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
use secrets::NativeSecrets;
use std::sync::Arc;

#[cfg(not(target_os = "macos"))]
use file::FileValues as SavedValues;
#[cfg(target_os = "macos")]
use preferences::Preferences as SavedValues;

struct NativeStorage {
    saved: SavedValues,
    session: MemoryValues,
    secrets: NativeSecrets,
    #[cfg(feature = "database")]
    databases: sqlite::SqliteDatabases,
}

impl StorageBackend for NativeStorage {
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
        Some(&self.secrets)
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
        secrets: NativeSecrets::of_user(),
        #[cfg(feature = "database")]
        databases: sqlite::SqliteDatabases::of_user(),
    })
}

/// Makes the folder of an app, which only the person may look into where the system has such rights.
#[cfg(any(test, feature = "database", not(target_os = "macos")))]
fn make_folder(folder: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();

    builder.recursive(true);

    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);

    builder.create(folder)
}
