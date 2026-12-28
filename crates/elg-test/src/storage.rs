//! An in-memory stand-in for what an app saves, so that tests never touch a person's data.

use elg_core::{Error, ErrorKind, Result};
use elg_platform::storage::{
    AppId, AppStorage, KeyValues, MemoryValues, StorageBackend, Value, use_storage,
};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

/// The id that views save under in a test that runs no app.
const TEST_ID: &str = "com.example.test";

thread_local! {
    /// The storages that are installed on this thread, the last of them in use.
    static INSTALLED: RefCell<Vec<(u64, Arc<FakeStorage>)>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// A [`StorageBackend`] that keeps the values in memory.
///
/// A [`TestWindow`](crate::TestWindow) has one, and so has an `AppHarness`. Give the same one to a second window or app
/// to see that it finds what the first saved. In a test with neither, use [`FakeStorage::install`].
#[derive(Default)]
pub struct FakeStorage {
    saved: FakeValues,
    session: FakeValues,
}

impl FakeStorage {
    /// A storage that has no values.
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// Makes this the storage of the current thread, under the id `com.example.test`, until what this returns is
    /// dropped.
    pub fn install(self: &Arc<Self>) -> StorageSession {
        StorageSession::new(self.clone())
    }

    /// Makes every use of the storage fail with `message`, as one that is full or blocked does, or work again with
    /// `None`.
    pub fn set_error(&self, message: Option<&str>) {
        self.saved.set_error(message);
        self.session.set_error(message);
    }

    /// Does what the end of the app does: the values of the session go, and those that were saved stay.
    pub fn restart(&self) {
        self.session.values.forget_all();
    }
}

impl StorageBackend for FakeStorage {
    fn saved(&self) -> &dyn KeyValues {
        &self.saved
    }

    fn session(&self) -> &dyn KeyValues {
        &self.session
    }

    fn end_session(&self) {
        self.restart();
    }
}

#[derive(Default)]
struct FakeValues {
    values: MemoryValues,
    error: Mutex<Option<String>>,
}

impl FakeValues {
    fn set_error(&self, message: Option<&str>) {
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = message.map(str::to_owned);
    }

    fn values(&self) -> Result<&MemoryValues> {
        match &*self.error.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(message) => Err(Error::new(ErrorKind::Platform, message.clone())),
            None => Ok(&self.values),
        }
    }
}

impl KeyValues for FakeValues {
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Value>> {
        self.values()?.get(app, key)
    }

    fn set(&self, app: &AppId, key: &str, value: &Value) -> Result<()> {
        self.values()?.set(app, key, value)
    }

    fn remove(&self, app: &AppId, key: &str) -> Result<()> {
        self.values()?.remove(app, key)
    }

    fn keys(&self, app: &AppId) -> Result<Vec<String>> {
        self.values()?.keys(app)
    }

    fn clear(&self, app: &AppId) -> Result<()> {
        self.values()?.clear(app)
    }
}

/// Keeps a [`FakeStorage`] in use on the current thread.
pub struct StorageSession {
    number: u64,
    storage: Arc<FakeStorage>,
}

impl StorageSession {
    /// Puts `storage` in use, in place of one that is.
    pub fn new(storage: Arc<FakeStorage>) -> Self {
        let number = NEXT.with(|next| next.replace(next.get() + 1));

        INSTALLED.with(|installed| installed.borrow_mut().push((number, storage.clone())));
        use_installed();

        Self { number, storage }
    }

    /// The storage that is in use on this thread, if one was put in use.
    pub fn installed() -> Option<Arc<FakeStorage>> {
        INSTALLED.with(|installed| {
            installed
                .borrow()
                .last()
                .map(|(_, storage)| storage.clone())
        })
    }

    /// The storage that this keeps in use.
    pub fn storage(&self) -> &Arc<FakeStorage> {
        &self.storage
    }
}

impl Drop for StorageSession {
    fn drop(&mut self) {
        // Windows can go in any order, so this takes out its own and not the last.
        INSTALLED.with(|installed| {
            installed
                .borrow_mut()
                .retain(|(number, _)| *number != self.number);
        });
        use_installed();
    }
}

fn use_installed() {
    use_storage(match StorageSession::installed() {
        Some(storage) => AppStorage {
            id: Some(AppId::new(TEST_ID)),
            backend: Some(storage),
        },
        None => AppStorage::default(),
    });
}
