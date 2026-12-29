//! The storage of an app that names a folder where there is none.

use super::database::{DatabaseBackend, DatabaseError, OpenDatabase, Upgrade};
use super::web::CookieJar;
use super::{AppId, KeyValues, Reply, SecretStore, StorageBackend, Value};
use elg_core::{Error, Result};
use std::sync::Arc;

/// Answers with an error where something is to be saved, so that nothing goes where the app does not look for it. What
/// a folder has no part in is that of the system.
pub(super) struct NoFolder {
    pub(super) error: Error,
    pub(super) system: Arc<dyn StorageBackend>,
}

impl StorageBackend for NoFolder {
    fn saved(&self) -> &dyn KeyValues {
        self
    }

    fn session(&self) -> &dyn KeyValues {
        self.system.session()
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
        self.system.end_session();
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
