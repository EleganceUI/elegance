//! Where the values of an app are kept on a desktop: in the preferences of macOS, and in a file elsewhere. Those of the
//! session are in memory, and secrets in the keychain of the system.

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
}

impl StorageBackend for NativeStorage {
    fn saved(&self) -> &dyn KeyValues {
        &self.saved
    }

    fn session(&self) -> &dyn KeyValues {
        &self.session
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
    })
}
