//! The storage of an app that names a folder where it can't have one.

use super::database::{DatabaseBackend, DatabaseError, OpenDatabase, Upgrade};
use super::web::CookieJar;
use super::{AppId, KeyValues, Reply, SecretStore, StorageBackend, Value};
use elg_core::{Error, ErrorKind, Result};
use std::io;
use std::path::Path;
use std::sync::Arc;

/// Answers with an error where something is to be saved, so that nothing goes where the app does not look for it. What
/// a folder has no part in is that of the system.
pub(super) struct NoFolder {
    error: Error,
    /// Whether the session is that of the system: where there are no folders, an app has no other. It is not where the
    /// path is no good, as an app that asked to be apart would then change the session of the first.
    has_session: bool,
    system: Arc<dyn StorageBackend>,
}

impl NoFolder {
    /// For a platform that has no folders.
    pub(super) fn unsupported(
        folder: &Path,
        system: Arc<dyn StorageBackend>,
    ) -> Arc<dyn StorageBackend> {
        Arc::new(Self {
            error: Error::platform(format!(
                "the storage can't be in the folder {folder:?}: this platform has no folders"
            )),
            has_session: true,
            system,
        })
    }

    /// For a path that names no folder, for the reason in `error`.
    pub(super) fn bad_path(
        folder: &Path,
        error: &io::Error,
        system: Arc<dyn StorageBackend>,
    ) -> Arc<dyn StorageBackend> {
        let kind = match error.kind() {
            io::ErrorKind::InvalidInput => ErrorKind::Usage,
            _ => ErrorKind::Platform,
        };

        Arc::new(Self {
            error: Error::new(
                kind,
                format!("the storage can't be in the folder {folder:?}: {error}"),
            ),
            has_session: false,
            system,
        })
    }
}

impl StorageBackend for NoFolder {
    fn saved(&self) -> &dyn KeyValues {
        self
    }

    fn session(&self) -> &dyn KeyValues {
        if self.has_session {
            self.system.session()
        } else {
            self
        }
    }

    fn databases(&self) -> Option<&dyn DatabaseBackend> {
        Some(self)
    }

    fn secrets(&self) -> Option<&dyn SecretStore> {
        self.system.secrets()
    }

    fn cookies(&self) -> Option<&dyn CookieJar> {
        self.system.cookies()
    }

    fn end_session(&self) {
        if self.has_session {
            self.system.end_session();
        }
    }
}

impl KeyValues for NoFolder {
    fn get(&self, _: &AppId, _: &str) -> Result<Option<Value>> {
        Err(self.error.clone())
    }

    fn set(&self, _: &AppId, _: &str, _: &Value) -> Result<()> {
        Err(self.error.clone())
    }

    fn remove(&self, _: &AppId, _: &str) -> Result<()> {
        Err(self.error.clone())
    }

    fn keys(&self, _: &AppId) -> Result<Vec<String>> {
        Err(self.error.clone())
    }

    fn clear(&self, _: &AppId) -> Result<()> {
        Err(self.error.clone())
    }
}

impl DatabaseBackend for NoFolder {
    fn open(
        &self,
        _: &AppId,
        _: &str,
        _: Upgrade,
        _: Reply<std::result::Result<(), DatabaseError>>,
    ) -> std::result::Result<OpenDatabase, DatabaseError> {
        Err(self.error.clone().into())
    }
}
