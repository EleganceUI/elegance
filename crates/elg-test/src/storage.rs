//! An in-memory stand-in for what an app saves, so that tests never touch a person's data.

use crate::clock;
use elg_core::{Error, ErrorKind, Result};
use elg_platform::storage::database::{
    DatabaseBackend, DatabaseConnection, DatabaseError, MemoryDatabases, OpenDatabase, Record,
    Scan, Upgrade, Write,
};
use elg_platform::storage::web::{Cookie, CookieJar, Expiry};
use elg_platform::storage::{
    AppId, AppStorage, KeyValues, MemoryValues, Reply, Secret, SecretError, SecretStore,
    StorageBackend, Value, use_storage,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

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
    cookies: Arc<FakeCookies>,
    secrets: Arc<FakeSecrets>,
    databases: FakeDatabases,
    folders: Arc<Mutex<Folders>>,
}

/// What is in the folders that apps named, by their paths. Nothing is written into one.
type Folders = HashMap<PathBuf, InFolder>;

#[derive(Clone, Default)]
struct InFolder {
    saved: Arc<MemoryValues>,
    databases: Arc<MemoryDatabases>,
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
        self.cookies.lock().error = message.map(str::to_owned);
        self.set_secret_error(message.map(|message| Error::platform(message).into()));
        self.set_database_error(message.map(|message| Error::platform(message).into()));
    }

    /// Makes every use of the secure storage alone fail with `error`, as a keychain that is locked does, or work again
    /// with `None`.
    pub fn set_secret_error(&self, error: Option<SecretError>) {
        self.secrets.lock().error = error;
    }

    /// Makes every use of the databases alone fail with `error`, those that are open included, or work again with
    /// `None`.
    pub fn set_database_error(&self, error: Option<DatabaseError>) {
        *lock(&self.databases.error) = error;
    }

    /// The cookies that are set and not over, with all that they were set with, which a page does not see. A cookie is
    /// over by the time of the [`TestClock`](crate::TestClock).
    pub fn cookies(&self) -> Vec<Cookie> {
        self.cookies.live()
    }

    /// Does what the end of the app does: the values of the session go, and those that were saved stay. The session of
    /// a `Storage` that is in a folder is its own, and goes with it.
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

    fn databases(&self) -> Option<&dyn DatabaseBackend> {
        Some(&self.databases)
    }

    fn secrets(&self) -> Option<&dyn SecretStore> {
        Some(&*self.secrets)
    }

    fn cookies(&self) -> Option<&dyn CookieJar> {
        Some(&*self.cookies)
    }

    fn in_folder(&self, folder: &Path) -> Option<Arc<dyn StorageBackend>> {
        let InFolder { saved, databases } = lock(&self.folders)
            .entry(folder.to_owned())
            .or_default()
            .clone();

        // As on a desktop: what is saved is found again by the path, and the session is new. It fails as this one does.
        Some(Arc::new(Self {
            saved: self.saved.with(saved),
            session: self.session.with(Arc::default()),
            cookies: self.cookies.clone(),
            secrets: self.secrets.clone(),
            databases: FakeDatabases {
                databases,
                error: self.databases.error.clone(),
            },
            folders: self.folders.clone(),
        }))
    }

    fn end_session(&self) {
        self.restart();
    }
}

#[derive(Default)]
struct FakeValues {
    values: Arc<MemoryValues>,
    error: Arc<Mutex<Option<String>>>,
}

impl FakeValues {
    /// Others, which fail when these do.
    fn with(&self, values: Arc<MemoryValues>) -> Self {
        Self {
            values,
            error: self.error.clone(),
        }
    }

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

/// Secrets in memory, that are answered at once.
#[derive(Default)]
struct FakeSecrets {
    state: Mutex<SecretState>,
}

#[derive(Default)]
struct SecretState {
    /// By the id of the app, in lower case, and the key.
    secrets: HashMap<(String, String), Secret>,
    error: Option<SecretError>,
}

impl FakeSecrets {
    fn lock(&self) -> MutexGuard<'_, SecretState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Answers what `ask` gives, or the error that was set.
    fn answer<T>(
        &self,
        reply: Reply<std::result::Result<T, SecretError>>,
        ask: impl FnOnce(&mut HashMap<(String, String), Secret>) -> T,
    ) {
        let answer = {
            let mut state = self.lock();

            match state.error.clone() {
                Some(error) => Err(error),
                None => Ok(ask(&mut state.secrets)),
            }
        };

        reply.send(answer);
    }
}

impl SecretStore for FakeSecrets {
    fn get(
        &self,
        app: &AppId,
        key: &str,
        reply: Reply<std::result::Result<Option<Secret>, SecretError>>,
    ) {
        self.answer(reply, |secrets| secrets.get(&name(app, key)).cloned());
    }

    fn set(
        &self,
        app: &AppId,
        key: &str,
        secret: Secret,
        reply: Reply<std::result::Result<(), SecretError>>,
    ) {
        self.answer(reply, |secrets| {
            secrets.insert(name(app, key), secret);
        });
    }

    fn remove(&self, app: &AppId, key: &str, reply: Reply<std::result::Result<(), SecretError>>) {
        self.answer(reply, |secrets| {
            secrets.remove(&name(app, key));
        });
    }
}

fn name(app: &AppId, key: &str) -> (String, String) {
    (app.folded().to_owned(), key.to_owned())
}

type DatabaseResult<T> = std::result::Result<T, DatabaseError>;

/// Databases in memory, that answer at once.
#[derive(Default)]
struct FakeDatabases {
    databases: Arc<MemoryDatabases>,
    error: Arc<Mutex<Option<DatabaseError>>>,
}

struct FakeConnection {
    connection: OpenDatabase,
    error: Arc<Mutex<Option<DatabaseError>>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

impl DatabaseBackend for FakeDatabases {
    fn open(
        &self,
        app: &AppId,
        name: &str,
        upgrade: Upgrade,
        opened: Reply<DatabaseResult<()>>,
    ) -> DatabaseResult<OpenDatabase> {
        if let Some(error) = lock(&self.error).clone() {
            return Err(error);
        }

        Ok(Box::new(FakeConnection {
            connection: self.databases.open(app, name, upgrade, opened)?,
            error: self.error.clone(),
        }))
    }
}

impl FakeConnection {
    /// Asks the database, or answers with the error that was set.
    fn ask<T>(
        &self,
        reply: Reply<DatabaseResult<T>>,
        ask: impl FnOnce(&dyn DatabaseConnection, Reply<DatabaseResult<T>>),
    ) {
        let error = lock(&self.error).clone();

        match error {
            Some(error) => reply.send(Err(error)),
            None => ask(&*self.connection, reply),
        }
    }
}

impl DatabaseConnection for FakeConnection {
    fn read(&self, scan: Scan, reply: Reply<DatabaseResult<Vec<Record>>>) {
        self.ask(reply, |database, reply| database.read(scan, reply));
    }

    fn count(&self, scan: Scan, reply: Reply<DatabaseResult<u64>>) {
        self.ask(reply, |database, reply| database.count(scan, reply));
    }

    fn write(&self, writes: Vec<Write>, reply: Reply<DatabaseResult<()>>) {
        self.ask(reply, |database, reply| database.write(writes, reply));
    }

    fn check(&self, reply: Reply<DatabaseResult<()>>) {
        self.ask(reply, |database, reply| database.check(reply));
    }
}

/// The cookies of a page that is at the root of its site.
#[derive(Default)]
struct FakeCookies {
    state: Mutex<CookieState>,
}

#[derive(Default)]
struct CookieState {
    /// Each with the time since 1970 that it is over at; none for one of the session.
    cookies: Vec<(Cookie, Option<Duration>)>,
    calendar: Calendar,
    error: Option<String>,
}

/// The time since 1970, which goes on from the real one as the clock of Elegance does. A test sets that clock, and one
/// that it makes begins at any number of seconds, which makes it no later.
struct Calendar {
    now: Duration,
    /// What the clock said then, and which it was.
    seconds: f64,
    clock: Option<u64>,
}

impl Default for Calendar {
    fn default() -> Self {
        Self {
            now: since_1970(SystemTime::now()),
            seconds: elg_core::seconds_now(),
            clock: clock::running().map(|clock| clock.number),
        }
    }
}

impl Calendar {
    fn now(&mut self) -> Duration {
        let seconds = elg_core::seconds_now();
        let running = clock::running();
        let number = running.map(|clock| clock.number);

        let before = if number == self.clock {
            self.seconds
        } else {
            running.map_or(seconds, |clock| clock.since)
        };
        let later = (seconds - before).max(0.0);

        self.now = self
            .now
            .saturating_add(Duration::try_from_secs_f64(later).unwrap_or(Duration::MAX));
        self.seconds = seconds;
        self.clock = number;

        self.now
    }
}

/// The time from 1970 to `time`, which is none for one before.
fn since_1970(time: SystemTime) -> Duration {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
}

/// What makes a cookie another one: all that a browser tells them apart by.
fn identity(cookie: &Cookie) -> (&str, &str, Option<String>, bool) {
    let domain = cookie.domain.as_deref().map(|domain| {
        domain
            .strip_prefix('.')
            .unwrap_or(domain)
            .to_ascii_lowercase()
    });

    (&cookie.name, &cookie.path, domain, cookie.partitioned)
}

impl FakeCookies {
    fn lock(&self) -> MutexGuard<'_, CookieState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The cookies that are not over.
    fn live(&self) -> Vec<Cookie> {
        let mut state = self.lock();
        let now = state.calendar.now();

        state
            .cookies
            .retain(|(_, over)| over.is_none_or(|over| over > now));

        state
            .cookies
            .iter()
            .map(|(cookie, _)| cookie.clone())
            .collect()
    }

    fn answer(&self) -> Result<()> {
        match &self.lock().error {
            Some(message) => Err(Error::new(ErrorKind::Platform, message.clone())),
            None => Ok(()),
        }
    }
}

impl CookieJar for FakeCookies {
    fn all(&self) -> Result<Vec<(String, String)>> {
        self.answer()?;

        Ok(self
            .live()
            .into_iter()
            .filter(|cookie| cookie.path == "/")
            .map(|cookie| (cookie.name, cookie.value))
            .collect())
    }

    fn set(&self, cookie: &Cookie) -> Result<()> {
        self.remove(cookie)?;

        let mut state = self.lock();
        let now = state.calendar.now();
        // A browser is told both in whole seconds.
        let over = match cookie.expiry {
            Expiry::Session => None,
            Expiry::After(age) => Some(now.saturating_add(Duration::from_secs(age.as_secs()))),
            Expiry::At(time) => Some(Duration::from_secs(since_1970(time).as_secs())),
        };

        state.cookies.push((cookie.clone(), over));

        Ok(())
    }

    fn remove(&self, cookie: &Cookie) -> Result<()> {
        self.answer()?;
        self.lock()
            .cookies
            .retain(|(known, _)| identity(known) != identity(cookie));

        Ok(())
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
