//! Where the values of an app are kept on a desktop: in the preferences of macOS, and in a file elsewhere. Those of the
//! session are in memory.

#[cfg(any(test, not(target_os = "macos")))]
mod file;
#[cfg(target_os = "macos")]
mod preferences;

use super::{KeyValues, MemoryValues, StorageBackend};
use std::sync::Arc;

#[cfg(not(target_os = "macos"))]
use file::FileValues as SavedValues;
#[cfg(target_os = "macos")]
use preferences::Preferences as SavedValues;

struct NativeStorage {
    saved: SavedValues,
    session: MemoryValues,
}

impl StorageBackend for NativeStorage {
    fn saved(&self) -> &dyn KeyValues {
        &self.saved
    }

    fn session(&self) -> &dyn KeyValues {
        &self.session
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
    })
}
