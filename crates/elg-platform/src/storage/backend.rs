//! What a system gives for storage.

use super::database::DatabaseBackend;
use super::web::CookieJar;
use super::{AppId, Reply, Secret, SecretError, Value};
use std::path::Path;
use std::sync::Arc;

/// Values that are kept by key, those of each app apart from the others'. The keys were checked by the caller.
///
/// Whatever stops it is an error that says what it was: a disk or a browser's storage that is full, one that may not
/// be used, and values that are there but cannot be read, which are left as they are.
pub trait KeyValues: Send + Sync {
    /// The value of `key`, and none where it has none.
    fn get(&self, app: &AppId, key: &str) -> elg_core::Result<Option<Value>>;

    /// Keeps `value` under `key`, in place of the one it had.
    fn set(&self, app: &AppId, key: &str, value: &Value) -> elg_core::Result<()>;

    /// Removes `key` and its value. A key that is not there is no error.
    fn remove(&self, app: &AppId, key: &str) -> elg_core::Result<()>;

    /// The keys that have a value, in any order.
    fn keys(&self, app: &AppId) -> elg_core::Result<Vec<String>>;

    /// Removes every value of `app`, those that cannot be read included.
    fn clear(&self, app: &AppId) -> elg_core::Result<()>;
}

/// Secrets that are kept by key, those of each app apart from the others'. The keys and the sizes were checked by the
/// caller.
///
/// It is asked on any thread and returns at once. The answer goes to the reply when it is there, in the order of the
/// calls. No error has a part of a secret.
pub trait SecretStore: Send + Sync {
    /// The secret of `key`, and none where it has none.
    fn get(&self, app: &AppId, key: &str, reply: Reply<Result<Option<Secret>, SecretError>>);

    /// Keeps `secret` under `key`, in place of the one it had.
    fn set(&self, app: &AppId, key: &str, secret: Secret, reply: Reply<Result<(), SecretError>>);

    /// Removes `key` and its secret. A key that is not there is no error.
    fn remove(&self, app: &AppId, key: &str, reply: Reply<Result<(), SecretError>>);
}

/// Where the values of apps are kept on a system. It is asked on any thread, which waits for the answer.
pub trait StorageBackend: Send + Sync {
    /// The values that are there the next time the app runs.
    fn saved(&self) -> &dyn KeyValues;

    /// The values that last as long as the app runs or, in a browser, as long as the tab.
    fn session(&self) -> &dyn KeyValues;

    /// The databases, where the system has them and they were built in (the feature `database`).
    fn databases(&self) -> Option<&dyn DatabaseBackend> {
        None
    }

    /// The secrets, where the system has a place for them.
    fn secrets(&self) -> Option<&dyn SecretStore> {
        None
    }

    /// The cookies of the page, where there is one.
    fn cookies(&self) -> Option<&dyn CookieJar> {
        None
    }

    /// A storage of its own, with the saved values and the databases of apps in `folder`, each app's in a folder with
    /// its id. The secrets are the same as here: what a system has for them is no folder. None where there are no
    /// folders.
    fn in_folder(&self, _folder: &Path) -> Option<Arc<dyn StorageBackend>> {
        None
    }

    /// The run of the app has ended: the values of the session go, where no tab keeps them.
    fn end_session(&self) {}
}
