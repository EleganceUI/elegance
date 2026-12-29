//! The values of an app in one file, for a system that has no store of settings for every program, and for an app that
//! names a folder of its own: `values` in the folder of the app.
//!
//! The file is text: a line that says what it is, and a line for each value, with its key and the value
//! ([`value_to_text`]) and a tab between them. It is replaced as a whole by one that is complete on the disk, so that
//! whatever ends the program or the machine leaves the values from before or those from after.

use super::make_folder;
use crate::storage::{AppId, KeyValues, Value, user_data_root, value_from_text, value_to_text};
use elg_core::disk_cache::STALE_TMP_AGE;
use elg_core::{Error, ErrorKind, Os, Result};
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

const FILE: &str = "values";
const HEADER: &str = "elegance-values 1";
/// The extension of a file that is being written, before it takes the place of the other.
const NEXT: &str = "next";
/// The largest file (16 MiB). It is read and written as a whole, so what is larger belongs in files of its own.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// How long a program waits for another of the same app that is writing, which takes a moment.
const LOCK_TIMEOUT: Duration = Duration::from_secs(2);

type Values = BTreeMap<String, Value>;

/// The files of apps, each in a folder with the id of the app.
pub struct FileValues {
    /// The folder that has those of the apps; none where the system does not say which it is.
    root: Option<PathBuf>,
    /// The file that was read last, so that reading a value does not read the file again. It is held for a moment, and
    /// never while the lock of a file is waited for.
    read: Mutex<Option<ReadFile>>,
}

struct ReadFile {
    path: PathBuf,
    stamp: Stamp,
    values: Values,
}

/// Which file it is, for no two that follow each other to have the same; none for no file. A file is never written
/// again once it has its name, so one of the same stamp has the same values.
type Stamp = Option<(SystemTime, u64, FileNumber)>;

/// The device and the number of a file, which its size and time do not tell from one of the same moment. Windows has
/// none that the standard library gives, and there the time is finer.
type FileNumber = Option<(u64, u64)>;

impl FileValues {
    /// The files of the person who runs this.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn of_user() -> Self {
        Self::in_folder(user_data_root(Os::current(), &|name| {
            std::env::var(name).ok()
        }))
    }

    pub(super) fn in_folder(root: Option<PathBuf>) -> Self {
        Self {
            root,
            read: Mutex::new(None),
        }
    }

    fn file(&self, app: &AppId) -> Result<PathBuf> {
        let root = self.root.as_ref().ok_or_else(|| {
            Error::new(
                ErrorKind::Platform,
                "the system does not say where apps keep their data: neither HOME nor its own variable is set",
            )
        })?;

        Ok(root.join(app.folded()).join(FILE))
    }

    fn lock_read(&self) -> MutexGuard<'_, Option<ReadFile>> {
        self.read.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Gives the values of `app` to `use_values`, from the file where it changed since it was read.
    fn with_values<R>(&self, app: &AppId, use_values: impl FnOnce(&Values) -> R) -> Result<R> {
        let path = self.file(app)?;

        if let Some(read) = &*self.lock_read()
            && read.path == path
            && read.stamp == stamp(&path)
        {
            return Ok(use_values(&read.values));
        }

        // `read` is free from here on: a thread that writes has the lock of the file as it takes `read`, so one that
        // waited for that lock with `read` in its hands would hold up both.
        //
        // What another program does to the file meanwhile can keep it from being opened, on Windows above all. With the
        // lock nobody does.
        let (stamp, values) = load(&path).or_else(|error| match lock(&path) {
            Ok(_lock) => load(&path),
            Err(_) => Err(error),
        })?;
        let answer = use_values(&values);

        // A thread may have put a later file here meanwhile. Its stamp tells the next one to read that again.
        *self.lock_read() = Some(ReadFile {
            path,
            stamp,
            values,
        });

        Ok(answer)
    }

    /// Changes the values of `app` as they are in the file now, whoever wrote them last. The file is written where
    /// `edit` says that it changed something.
    fn change(&self, app: &AppId, edit: impl FnOnce(&mut Values) -> bool) -> Result<()> {
        let path = self.file(app)?;
        let _lock = lock(&path)?;
        let (_, mut values) = load(&path)?;

        if !edit(&mut values) {
            return Ok(());
        }

        let text = write_values(&values);

        if text.len() as u64 > MAX_BYTES {
            return Err(Error::new(
                ErrorKind::Platform,
                format!("the storage of the app is full: it holds {MAX_BYTES} bytes"),
            ));
        }

        let stamp =
            replace(&path, text.as_bytes()).map_err(|error| failed("write", &path, &error))?;

        *self.lock_read() = Some(ReadFile {
            path,
            stamp,
            values,
        });

        Ok(())
    }
}

impl KeyValues for FileValues {
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Value>> {
        self.with_values(app, |values| values.get(key).cloned())
    }

    fn set(&self, app: &AppId, key: &str, value: &Value) -> Result<()> {
        self.change(app, |values| {
            values.insert(key.to_owned(), value.clone()).as_ref() != Some(value)
        })
    }

    fn remove(&self, app: &AppId, key: &str) -> Result<()> {
        self.change(app, |values| values.remove(key).is_some())
    }

    fn keys(&self, app: &AppId) -> Result<Vec<String>> {
        self.with_values(app, |values| values.keys().cloned().collect())
    }

    fn clear(&self, app: &AppId) -> Result<()> {
        let path = self.file(app)?;
        let _lock = lock(&path)?;

        *self.lock_read() = None;

        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(failed("remove", &path, &error))
            }
            _ => Ok(()),
        }
    }
}

fn failed(what: &str, path: &Path, error: &io::Error) -> Error {
    Error::new(
        ErrorKind::Platform,
        format!(
            "can't {what} the storage of the app, {}: {error}",
            path.display()
        ),
    )
}

fn unreadable(path: &Path, why: &str) -> Error {
    Error::new(
        ErrorKind::Resource,
        format!(
            "the storage of the app, {}, can't be read: {why}",
            path.display()
        ),
    )
}

/// The stamp of the file that has the name `path` now.
fn stamp(path: &Path) -> Stamp {
    stamp_of(&fs::symlink_metadata(path).ok()?)
}

fn stamp_of(facts: &fs::Metadata) -> Stamp {
    Some((facts.modified().ok()?, facts.len(), file_number(facts)))
}

#[cfg(unix)]
fn file_number(facts: &fs::Metadata) -> FileNumber {
    use std::os::unix::fs::MetadataExt;

    Some((facts.dev(), facts.ino()))
}

#[cfg(not(unix))]
fn file_number(_: &fs::Metadata) -> FileNumber {
    None
}

/// Takes the turn of this program among those of the same app, until the file is dropped.
fn lock(path: &Path) -> Result<File> {
    let folder = path.parent().unwrap_or(path);

    make_folder(folder).map_err(|error| failed("make the folder of", folder, &error))?;

    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))
        .map_err(|error| failed("lock", path, &error))?;
    let until = Instant::now() + LOCK_TIMEOUT;

    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            // A file system that has no locks: the file is still replaced as a whole.
            Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Unsupported => {
                return Ok(file);
            }
            Err(TryLockError::Error(error)) => return Err(failed("lock", path, &error)),
            Err(TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(Error::new(
                    ErrorKind::Platform,
                    "another program of this app holds its storage",
                ));
            }
        }
    }
}

/// The values in the file at `path`, and the stamp of that same file, whatever takes its name meanwhile. Where there is
/// no file there are no values.
fn load(path: &Path) -> Result<(Stamp, Values)> {
    let Some(file) = open(path)? else {
        return Ok((None, Values::new()));
    };
    let facts = file
        .metadata()
        .map_err(|error| failed("read", path, &error))?;
    let mut bytes = Vec::new();

    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| failed("read", path, &error))?;

    if bytes.len() as u64 > MAX_BYTES {
        return Err(unreadable(path, "it is too large"));
    }

    let values = String::from_utf8(bytes)
        .ok()
        .and_then(|text| read_values(&text))
        .ok_or_else(|| unreadable(path, "it is damaged, or a later version wrote it"))?;

    Ok((stamp_of(&facts), values))
}

/// Opens the file at `path`; none where there is none, which another program may see to at any time. What is not a file
/// is not opened: a link leads elsewhere, and a pipe has no end.
fn open(path: &Path) -> Result<Option<File>> {
    let opened = fs::symlink_metadata(path).and_then(|facts| {
        if facts.is_file() {
            File::open(path).map(Some)
        } else {
            Ok(None)
        }
    });

    match opened {
        Ok(Some(file)) => Ok(Some(file)),
        Ok(None) => Err(unreadable(path, "it is not a file that may be read")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed("read", path, &error)),
    }
}

/// Puts `bytes` in the place of the file at `path`, and gives the stamp of the new one.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<Stamp> {
    remove_leftovers(path);

    let (next, mut file) = make_next(path)?;
    let written = file.write_all(bytes).and_then(|()| {
        // On the disk before it takes the name: a machine that stops has the one file or the other.
        file.sync_all()?;
        file.metadata()
    });

    // Windows gives no other name to a file that is open.
    drop(file);

    written
        .and_then(|facts| {
            fs::rename(&next, path)?;

            Ok(stamp_of(&facts))
        })
        .inspect_err(|_| {
            let _ = fs::remove_file(&next);
        })
}

/// Makes a file beside `path` that no other program has: where the file system has no locks, two may write at once.
fn make_next(path: &Path) -> io::Result<(PathBuf, File)> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);

    let mut options = File::options();

    // Not one that is there, which may be a link to another file.
    options.write(true).create_new(true);

    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);

    loop {
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let next = path.with_extension(format!("{}.{number}.{NEXT}", std::process::id()));

        match options.open(&next) {
            // From a program that had the number of this one.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            opened => return opened.map(|file| (next, file)),
        }
    }
}

/// Removes what programs that were ended as they wrote have left beside `path`. A file that is not old may be one that
/// is being written.
fn remove_leftovers(path: &Path) {
    let files = path.parent().and_then(|folder| fs::read_dir(folder).ok());

    for file in files.into_iter().flatten().flatten() {
        let is_old = || {
            let age = file.metadata().ok()?.modified().ok()?.elapsed().ok()?;

            Some(age > STALE_TMP_AGE)
        };

        if file.path().extension().is_some_and(|it| it == NEXT) && is_old() == Some(true) {
            let _ = fs::remove_file(file.path());
        }
    }
}

fn write_values(values: &Values) -> String {
    let mut text = format!("{HEADER}\n");

    for (key, value) in values {
        escape(key, &mut text);
        text.push('\t');
        escape(&value_to_text(value), &mut text);
        text.push('\n');
    }

    text
}

/// Reads what [`write_values`] wrote; none where a part of it is anything else, so that nothing is lost unseen.
fn read_values(text: &str) -> Option<Values> {
    // Every line has its end, so a file whose last one has none lacks a part.
    text.strip_prefix(HEADER)?
        .strip_prefix('\n')
        .filter(|lines| lines.is_empty() || lines.ends_with('\n'))?
        .split_terminator('\n')
        .map(|line| {
            let (key, value) = line.split_once('\t')?;

            Some((unescape(key)?, value_from_text(&unescape(value)?)?))
        })
        .collect()
}

fn escape(text: &str, into: &mut String) {
    for c in text.chars() {
        match c {
            '\\' => into.push_str("\\\\"),
            '\n' => into.push_str("\\n"),
            '\t' => into.push_str("\\t"),
            _ => into.push(c),
        }
    }
}

fn unescape(text: &str) -> Option<String> {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();

    while let Some(c) = chars.next() {
        plain.push(match c {
            '\\' => match chars.next()? {
                '\\' => '\\',
                'n' => '\n',
                't' => '\t',
                _ => return None,
            },
            _ => c,
        });
    }

    Some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    static FOLDERS: AtomicU64 = AtomicU64::new(0);

    /// A folder of a test, which goes with all that is in it when the test ends however it ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let number = FOLDERS.fetch_add(1, Ordering::Relaxed);
            let name = format!("elg-storage-{}-{number}", std::process::id());

            Self(std::env::temp_dir().join(name))
        }

        /// The storage as a program that starts now finds it.
        fn open(&self) -> FileValues {
            FileValues::in_folder(Some(self.0.clone()))
        }

        fn file(&self) -> PathBuf {
            self.0.join("com.example.notes").join(FILE)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn notes() -> AppId {
        AppId::new("com.example.Notes").unwrap()
    }

    #[test]
    fn a_value_is_there_when_the_app_runs_again() {
        let folder = Folder::new();
        let odd = "key = \\ with\u{2028} \"everything\"";
        let text = Value::Text("two\nlines\tand \\n, 🙂\r\n".to_owned());

        assert_eq!(folder.open().get(&notes(), "width").unwrap(), None);

        folder.open().set(&notes(), "width", &240.5.into()).unwrap();
        folder.open().set(&notes(), odd, &text).unwrap();

        let again = folder.open();

        assert_eq!(again.get(&notes(), "width").unwrap(), Some(240.5.into()));
        assert_eq!(again.get(&notes(), odd).unwrap(), Some(text));
        assert_eq!(again.keys(&notes()).unwrap(), [odd, "width"]);

        again.remove(&notes(), "width").unwrap();
        assert_eq!(folder.open().keys(&notes()).unwrap(), [odd]);

        again.clear(&notes()).unwrap();
        again.clear(&notes()).unwrap();
        assert!(folder.open().keys(&notes()).unwrap().is_empty());
    }

    #[test]
    fn each_app_has_a_folder_of_its_own() {
        let folder = Folder::new();
        let store = folder.open();
        let mail = AppId::new("com.example.mail").unwrap();

        store.set(&notes(), "theme", &"dark".into()).unwrap();
        assert_eq!(store.get(&mail, "theme").unwrap(), None);

        store.set(&mail, "theme", &"light".into()).unwrap();
        store.clear(&mail).unwrap();
        assert_eq!(store.get(&notes(), "theme").unwrap(), Some("dark".into()));
    }

    #[test]
    fn two_programs_of_an_app_see_and_keep_what_the_other_saved() {
        let folder = Folder::new();
        let (one, other) = (folder.open(), folder.open());

        one.set(&notes(), "a", &1.into()).unwrap();
        assert_eq!(other.get(&notes(), "a").unwrap(), Some(1.into()));

        other.set(&notes(), "bb", &2.into()).unwrap();
        one.set(&notes(), "ccc", &3.into()).unwrap();

        assert_eq!(other.keys(&notes()).unwrap(), ["a", "bb", "ccc"]);
    }

    #[test]
    fn programs_that_save_at_the_same_time_lose_nothing() {
        let folder = Folder::new();

        std::thread::scope(|scope| {
            for program in 0..4 {
                let store = folder.open();

                scope.spawn(move || {
                    for number in 0..10 {
                        let key = format!("{program}.{number}");

                        store.set(&notes(), &key, &number.into()).unwrap();
                    }
                });
            }
        });

        assert_eq!(folder.open().keys(&notes()).unwrap().len(), 40);
    }

    #[test]
    fn a_program_that_ended_as_it_wrote_leaves_the_values_from_before() {
        let folder = Folder::new();
        let (left, writing) = (
            folder.file().with_extension("1.0.next"),
            folder.file().with_extension("2.0.next"),
        );

        folder.open().set(&notes(), "a", &1.into()).unwrap();
        fs::write(&left, "elegance-val").unwrap();
        fs::write(&writing, "elegance-val").unwrap();
        File::options()
            .write(true)
            .open(&left)
            .and_then(|file| file.set_modified(SystemTime::now() - 2 * STALE_TMP_AGE))
            .unwrap();

        assert_eq!(folder.open().get(&notes(), "a").unwrap(), Some(1.into()));

        folder.open().set(&notes(), "a", &2.into()).unwrap();

        assert_eq!(folder.open().get(&notes(), "a").unwrap(), Some(2.into()));
        assert!(!left.exists());
        // That one may be of a program that is still at it.
        assert!(writing.exists());
    }

    #[test]
    fn values_of_the_same_size_and_time_are_not_taken_for_those_before_them() {
        let folder = Folder::new();
        let (one, other) = (folder.open(), folder.open());
        let time = SystemTime::now();
        let set_time = || {
            File::options()
                .write(true)
                .open(folder.file())
                .and_then(|file| file.set_modified(time))
                .unwrap();
        };

        one.set(&notes(), "a", &1.into()).unwrap();
        set_time();
        assert_eq!(other.get(&notes(), "a").unwrap(), Some(1.into()));

        one.set(&notes(), "a", &2.into()).unwrap();

        // A system that numbers no files has finer times instead.
        if stamp(&folder.file()).is_some_and(|(.., number)| number.is_some()) {
            set_time();
        }

        assert_eq!(other.get(&notes(), "a").unwrap(), Some(2.into()));
    }

    #[test]
    fn values_that_come_and_go_while_they_are_read_are_never_an_error_or_there_afterwards() {
        let folder = Folder::new();
        let writer = folder.open();
        let readers: Vec<FileValues> = (0..4).map(|_| folder.open()).collect();

        // It goes as the writer ends, however that ends.
        let writing = Arc::new(());
        let is_writing = Arc::downgrade(&writing);

        std::thread::scope(|scope| {
            // The last is a thread of the program that writes.
            for reader in readers.iter().chain([&writer]) {
                let is_writing = is_writing.clone();

                scope.spawn(move || {
                    while is_writing.strong_count() > 0 {
                        reader.get(&notes(), "a").unwrap();
                    }
                });
            }

            let writer = &writer;

            scope.spawn(move || {
                for number in 0..100 {
                    writer.set(&notes(), "a", &number.into()).unwrap();
                    writer.clear(&notes()).unwrap();
                }

                drop(writing);
            });
        });

        for reader in &readers {
            assert_eq!(reader.get(&notes(), "a").unwrap(), None);
        }
    }

    #[test]
    fn a_thread_that_waits_to_read_the_file_does_not_hold_up_the_one_that_writes_it() {
        let folder = Folder::new();
        let store = folder.open();

        store.set(&notes(), "a", &1.into()).unwrap();

        let good = fs::read(folder.file()).unwrap();

        std::thread::scope(|scope| {
            // As a thread that writes has it, with a file that can't be read meanwhile.
            let writing = lock(&folder.file()).unwrap();

            fs::write(folder.file(), "").unwrap();

            let reading = scope.spawn(|| store.get(&notes(), "a"));

            std::thread::sleep(Duration::from_millis(100));

            // What was written is kept in memory before the file is given back.
            let begun = Instant::now();

            drop(store.lock_read());

            let waited = begun.elapsed();

            fs::write(folder.file(), good).unwrap();
            drop(writing);

            assert_eq!(reading.join().unwrap(), Ok(Some(1.into())));
            assert!(waited < LOCK_TIMEOUT / 2, "{waited:?}");
        });
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_place_of_a_file_is_not_followed() {
        let folder = Folder::new();
        let elsewhere = folder.0.join("elsewhere");

        folder.open().set(&notes(), "a", &1.into()).unwrap();
        fs::rename(folder.file(), &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, folder.file()).unwrap();

        let error = folder.open().get(&notes(), "a").unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Resource);
    }

    #[test]
    fn a_damaged_file_is_an_error_and_is_left_alone_until_it_is_cleared() {
        let folder = Folder::new();

        folder.open().set(&notes(), "a", &1.into()).unwrap();

        for damaged in [
            &b"elegance-values 2\n"[..],
            b"elegance-values 1\na\tz:1\n",
            b"elegance-values 1\nno tab\n",
            // The end of the text is missing.
            b"elegance-values 1\na\tt:Hel",
            b"\xff\xfe",
            b"",
        ] {
            fs::write(folder.file(), damaged).unwrap();

            let store = folder.open();
            let read = store.get(&notes(), "a").unwrap_err();
            let written = store.set(&notes(), "a", &2.into()).unwrap_err();

            assert_eq!(read.kind(), ErrorKind::Resource, "{damaged:?}");
            assert_eq!(written.kind(), ErrorKind::Resource, "{damaged:?}");
            assert_eq!(fs::read(folder.file()).unwrap(), damaged);
        }

        let store = folder.open();

        store.clear(&notes()).unwrap();
        store.set(&notes(), "a", &2.into()).unwrap();

        assert_eq!(store.get(&notes(), "a").unwrap(), Some(2.into()));
    }

    #[test]
    fn storage_that_cannot_be_used_or_is_full_is_an_error() {
        let nowhere = FileValues::in_folder(None);

        assert_eq!(
            nowhere.get(&notes(), "a").unwrap_err().kind(),
            ErrorKind::Platform
        );

        let folder = Folder::new();

        fs::write(&folder.0, "a file where the folder would be").unwrap();

        let error = folder.open().set(&notes(), "a", &1.into()).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Platform);
        fs::remove_file(&folder.0).unwrap();

        let store = folder.open();
        let large = Value::Text("a".repeat(MAX_BYTES as usize));

        store.set(&notes(), "a", &1.into()).unwrap();

        let error = store.set(&notes(), "b", &large).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Platform);
        assert!(error.message().contains("full"), "{error}");
        assert_eq!(folder.open().keys(&notes()).unwrap(), ["a"]);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_person_can_look_at_the_file() {
        use std::os::unix::fs::PermissionsExt;

        let folder = Folder::new();

        folder.open().set(&notes(), "a", &1.into()).unwrap();

        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

        assert_eq!(mode(&folder.file()), 0o600);
        assert_eq!(mode(folder.file().parent().unwrap()), 0o700);
    }
}
