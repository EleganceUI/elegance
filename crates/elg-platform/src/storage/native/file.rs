//! The values of an app in one file, for a system that has no store of settings for every program: `values` in the
//! folder of the app.
//!
//! The file is text: a line that says what it is, and a line for each value, with its key and the value
//! ([`value_to_text`]) and a tab between them. It is replaced as a whole by one that is complete on the disk, so that
//! whatever ends the program or the machine leaves the values from before or those from after.

use crate::storage::{AppId, KeyValues, Value, user_data_root, value_from_text, value_to_text};
use elg_core::disk_cache::{ReadOutcome, read_bounded_regular};
use elg_core::{Error, ErrorKind, Os, Result};
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

const FILE: &str = "values";
const HEADER: &str = "elegance-values 1";
/// The largest file (16 MiB). It is read and written as a whole, so what is larger belongs in files of its own.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// How long a program waits for another of the same app that is writing, which takes a moment.
const LOCK_TIMEOUT: Duration = Duration::from_secs(2);

type Values = BTreeMap<String, Value>;

/// The files of apps, each in a folder with the id of the app.
pub struct FileValues {
    /// The folder that has those of the apps; none where the system does not say which it is.
    root: Option<PathBuf>,
    /// The file that was read last, so that reading a value does not read the file again.
    read: Mutex<Option<ReadFile>>,
}

struct ReadFile {
    path: PathBuf,
    stamp: Stamp,
    values: Values,
}

/// What another program that writes the file changes in it.
type Stamp = Option<(SystemTime, u64)>;

impl FileValues {
    /// The files of the person who runs this.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn of_user() -> Self {
        Self::in_folder(user_data_root(Os::current(), &|name| {
            std::env::var(name).ok()
        }))
    }

    fn in_folder(root: Option<PathBuf>) -> Self {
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
        let stamp = stamp(&path);
        let mut read = self.lock_read();

        if let Some(read) = &*read
            && read.path == path
            && read.stamp == stamp
        {
            return Ok(use_values(&read.values));
        }

        let values = load(&path)?;
        let answer = use_values(&values);

        *read = Some(ReadFile {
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
        let mut values = load(&path)?;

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

        replace(&path, text.as_bytes()).map_err(|error| failed("write", &path, &error))?;

        *self.lock_read() = Some(ReadFile {
            stamp: stamp(&path),
            path,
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

fn stamp(path: &Path) -> Stamp {
    let facts = fs::metadata(path).ok()?;

    Some((facts.modified().ok()?, facts.len()))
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

/// Makes the folder of an app, which only the person may look into where the system has such rights.
fn make_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();

    builder.recursive(true);

    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);

    builder.create(folder)
}

fn load(path: &Path) -> Result<Values> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Values::new()),
        Err(error) => return Err(failed("read", path, &error)),
        Ok(_) => {}
    }

    let bytes = match read_bounded_regular(path, MAX_BYTES) {
        ReadOutcome::Ok(bytes) => bytes,
        ReadOutcome::TooLarge => return Err(unreadable(path, "it is too large")),
        ReadOutcome::Unusable => return Err(unreadable(path, "it is not a file that may be read")),
    };

    String::from_utf8(bytes)
        .ok()
        .and_then(|text| read_values(&text))
        .ok_or_else(|| unreadable(path, "it is damaged, or a later version wrote it"))
}

/// Puts `bytes` in the place of the file at `path`.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // The lock is held, so no one else has a file of this name; one that is there is from a program that was ended.
    let next = path.with_extension("next");
    let mut options = File::options();

    options.write(true).create(true).truncate(true);

    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);

    let written = options.open(&next).and_then(|mut file| {
        file.write_all(bytes)?;
        // On the disk before it takes the name: a machine that stops has the one file or the other.
        file.sync_all()
    });

    written
        .and_then(|()| fs::rename(&next, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&next);
        })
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
    text.strip_prefix(HEADER)?
        .strip_prefix('\n')?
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
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// A folder of a test, which goes with all that is in it when the test ends however it ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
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

        folder.open().set(&notes(), "a", &1.into()).unwrap();
        fs::write(folder.file().with_extension("next"), "elegance-val").unwrap();

        assert_eq!(folder.open().get(&notes(), "a").unwrap(), Some(1.into()));

        folder.open().set(&notes(), "a", &2.into()).unwrap();

        assert_eq!(folder.open().get(&notes(), "a").unwrap(), Some(2.into()));
        assert!(!folder.file().with_extension("next").exists());
    }

    #[test]
    fn a_damaged_file_is_an_error_and_is_left_alone_until_it_is_cleared() {
        let folder = Folder::new();

        folder.open().set(&notes(), "a", &1.into()).unwrap();

        for damaged in [
            &b"elegance-values 2\n"[..],
            b"elegance-values 1\na\tz:1\n",
            b"elegance-values 1\nno tab\n",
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
