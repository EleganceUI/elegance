//! What a system gives for storage.

use super::web::CookieJar;
use super::{AppId, Value};
use elg_core::Result;

/// Values that are kept by key, those of each app apart from the others'. The keys were checked by the caller.
///
/// Whatever stops it is an error that says what it was: a disk or a browser's storage that is full, one that may not
/// be used, and values that are there but cannot be read, which are left as they are.
pub trait KeyValues: Send + Sync {
    /// The value of `key`, and none where it has none.
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Value>>;

    /// Keeps `value` under `key`, in place of the one it had.
    fn set(&self, app: &AppId, key: &str, value: &Value) -> Result<()>;

    /// Removes `key` and its value. A key that is not there is no error.
    fn remove(&self, app: &AppId, key: &str) -> Result<()>;

    /// The keys that have a value, in any order.
    fn keys(&self, app: &AppId) -> Result<Vec<String>>;

    /// Removes every value of `app`, those that cannot be read included.
    fn clear(&self, app: &AppId) -> Result<()>;
}

/// Where the values of apps are kept on a system. It is asked on the UI thread, which waits for the answer.
pub trait StorageBackend: Send + Sync {
    /// The values that are there the next time the app runs.
    fn saved(&self) -> &dyn KeyValues;

    /// The values that last as long as the app runs or, in a browser, as long as the tab.
    fn session(&self) -> &dyn KeyValues;

    /// The cookies of the page, where there is one.
    fn cookies(&self) -> Option<&dyn CookieJar> {
        None
    }

    /// The run of the app has ended: the values of the session go, where no tab keeps them.
    fn end_session(&self) {}
}
