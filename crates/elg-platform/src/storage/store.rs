//! The two stores of values that an app uses.

use super::current::with_backend;
use super::{AppId, FromValue, KeyValues, Storage, Value};
use elg_core::{Error, ErrorKind, Result};

/// The longest key, in bytes.
pub const MAX_KEY_BYTES: usize = 1024;

/// Values that are kept under a key: settings and other small ones. [`kv`] and [`session`] give one.
///
/// A call answers at once, so that what was saved can be read before the first frame, and what it saved is there when
/// it returns. It takes a file or a call to another program for that: save a value when it is settled, as when a drag
/// ends, and not at each of its steps.
///
/// What stops a call is an [`Error`]: no id of the app and a key that is empty, too long or has control characters
/// ([`ErrorKind::Usage`]), storage that is full or may not be used ([`ErrorKind::Platform`]), and values that are
/// there but cannot be read ([`ErrorKind::Resource`]), which nothing but [`clear`](Self::clear) and a new value in
/// place of a single one removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyValueStore {
    /// Whose values they are; none for the app that the thread saves for.
    storage: Option<Storage>,
    lasting: Lasting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lasting {
    Saved,
    Session,
}

/// The values that the app saves, which are there the next time it runs: in `UserDefaults` on macOS, in a file in the
/// app's folder of `%APPDATA%` on Windows and of `$XDG_DATA_HOME` on Linux, and in `localStorage` on the web.
///
/// A browser holds about 5 MiB for all the pages of an origin, and a person can clear it. Safari deletes it after
/// seven days in which they used Safari and not the site.
///
/// ```no_run
/// # use elg_platform::storage;
/// # fn main() -> Result<(), elg_core::Error> {
/// let kv = storage::kv();
///
/// kv.set("sidebar.width", 240.0)?;
///
/// let width: Option<f64> = kv.get("sidebar.width")?;
/// # Ok(())
/// # }
/// ```
pub fn kv() -> KeyValueStore {
    KeyValueStore::saved_in(None)
}

/// The values that last as long as the app runs, and are never written to a disk by it. On the web they are in
/// `sessionStorage`, which belongs to one tab and is there after the page is loaded again.
pub fn session() -> KeyValueStore {
    KeyValueStore::session_in(None)
}

impl KeyValueStore {
    pub(super) fn saved_in(storage: Option<Storage>) -> Self {
        Self {
            storage,
            lasting: Lasting::Saved,
        }
    }

    pub(super) fn session_in(storage: Option<Storage>) -> Self {
        Self {
            storage,
            lasting: Lasting::Session,
        }
    }

    /// The value of `key`, and none where nothing was saved under it. A value that cannot be read as a `T` is an
    /// error, not none: it is there, and was saved as something else.
    pub fn get<T: FromValue>(&self, key: &str) -> Result<Option<T>> {
        check_key(key)?;

        let value = self.ask(|values, app| values.get(app, key))?;

        let Some(value) = value else {
            return Ok(None);
        };

        let kind = value.describe();

        match T::from_value(value) {
            Some(value) => Ok(Some(value)),
            None => Err(Error::new(
                ErrorKind::Usage,
                format!(
                    "the value saved under {key:?} is {kind} and cannot be read as {}",
                    std::any::type_name::<T>()
                ),
            )),
        }
    }

    /// Saves `value` under `key`, in place of the one it had.
    pub fn set(&self, key: &str, value: impl Into<Value>) -> Result<()> {
        check_key(key)?;

        let value = value.into();

        self.ask(|values, app| values.set(app, key, &value))
    }

    /// Removes `key` and its value. A key that is not there is no error.
    pub fn remove(&self, key: &str) -> Result<()> {
        check_key(key)?;

        self.ask(|values, app| values.remove(app, key))
    }

    /// The keys that have a value, in the order of their characters.
    pub fn keys(&self) -> Result<Vec<String>> {
        let mut keys = self.ask(|values, app| values.keys(app))?;

        keys.sort_unstable();

        Ok(keys)
    }

    /// Removes every value of this store. Those of other apps are left alone, and so are those of the other store.
    pub fn clear(&self) -> Result<()> {
        self.ask(|values, app| values.clear(app))
    }

    fn ask<R>(&self, ask: impl FnOnce(&dyn KeyValues, &AppId) -> Result<R>) -> Result<R> {
        with_backend(self.storage.as_ref(), |backend, app| {
            let values = match self.lasting {
                Lasting::Saved => backend.saved(),
                Lasting::Session => backend.session(),
            };

            ask(values, app)
        })
    }
}

fn check_key(key: &str) -> Result<()> {
    if key.is_empty() || key.len() > MAX_KEY_BYTES || key.contains(char::is_control) {
        return Err(Error::new(
            ErrorKind::Usage,
            format!(
                "a key of the storage has 1 to {MAX_KEY_BYTES} bytes and no control characters"
            ),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{
        AppStorage, MemoryValues, SecretError, StorageBackend, secure, use_storage,
    };
    use std::pin::pin;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};

    #[derive(Default)]
    struct Memory {
        saved: MemoryValues,
        session: MemoryValues,
    }

    impl StorageBackend for Memory {
        fn saved(&self) -> &dyn KeyValues {
            &self.saved
        }

        fn session(&self) -> &dyn KeyValues {
            &self.session
        }
    }

    fn run_as(id: &str, backend: &Arc<Memory>) {
        use_storage(AppStorage {
            id: Some(AppId::new(id)),
            backend: Some(backend.clone()),
        });
    }

    #[test]
    fn a_saved_value_is_read_back_removed_and_cleared() {
        run_as("com.example.notes", &Arc::default());

        kv().set("sidebar.width", 240.0).unwrap();
        kv().set("name", "Notes").unwrap();
        kv().set("open", true).unwrap();

        assert_eq!(kv().get("sidebar.width"), Ok(Some(240.0)));
        assert_eq!(kv().get("name"), Ok(Some("Notes".to_owned())));
        assert_eq!(kv().get::<bool>("closed"), Ok(None));
        assert_eq!(kv().keys().unwrap(), ["name", "open", "sidebar.width"]);

        kv().remove("open").unwrap();
        kv().remove("open").unwrap();

        assert_eq!(kv().get::<bool>("open"), Ok(None));

        kv().clear().unwrap();

        assert!(kv().keys().unwrap().is_empty());
    }

    #[test]
    fn the_session_and_the_saved_values_are_two_stores() {
        run_as("com.example.notes", &Arc::default());

        kv().set("draft", "saved").unwrap();
        session().set("draft", "Hello").unwrap();
        kv().clear().unwrap();

        assert_eq!(session().get("draft"), Ok(Some("Hello".to_owned())));
        assert_eq!(kv().get::<String>("draft"), Ok(None));
    }

    #[test]
    fn apps_with_different_ids_do_not_see_each_others_values() {
        let shared = Arc::default();

        run_as("com.example.notes", &shared);
        kv().set("theme", "dark").unwrap();

        run_as("com.example.mail", &shared);
        assert_eq!(kv().get::<String>("theme"), Ok(None));
        kv().clear().unwrap();

        run_as("com.example.notes", &shared);
        assert_eq!(kv().get("theme"), Ok(Some("dark".to_owned())));
    }

    #[test]
    fn a_value_of_another_type_is_an_error_and_stays() {
        run_as("com.example.notes", &Arc::default());
        kv().set("theme", "dark").unwrap();

        let error = kv().get::<f64>("theme").unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Usage);
        assert!(error.message().contains("\"theme\" is text"), "{error}");
        assert_eq!(kv().get("theme"), Ok(Some("dark".to_owned())));
    }

    #[test]
    fn without_an_id_and_with_one_that_was_refused_nothing_is_saved() {
        let backend: Arc<Memory> = Arc::default();

        use_storage(AppStorage {
            id: None,
            backend: Some(backend.clone()),
        });

        assert_eq!(kv().set("a", 1).unwrap_err().kind(), ErrorKind::Usage);
        assert_eq!(kv().keys().unwrap_err().kind(), ErrorKind::Usage);

        run_as("notes", &backend);

        let error = session().set("a", 1).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Usage);
        assert!(error.message().contains("\"notes\""), "{error}");
    }

    #[test]
    fn where_there_is_no_browser_cookies_are_not_supported_with_or_without_an_id() {
        let backend: Arc<Memory> = Arc::default();

        for id in [None, Some(AppId::new("com.example.notes"))] {
            use_storage(AppStorage {
                id,
                backend: Some(backend.clone()),
            });

            let error = crate::storage::web::cookies().all().unwrap_err();

            assert_eq!(error.kind(), ErrorKind::Platform);
            assert!(error.message().contains("not supported"), "{error}");
        }
    }

    #[test]
    fn where_there_is_no_place_for_secrets_the_answer_is_that_they_are_unavailable() {
        run_as("com.example.notes", &Arc::default());

        let answer = pin!(secure().get("token"));
        let answer = answer.poll(&mut Context::from_waker(Waker::noop()));

        assert!(
            matches!(answer, Poll::Ready(Err(SecretError::Unavailable(_)))),
            "{answer:?}"
        );
    }

    #[test]
    fn a_key_that_is_empty_too_long_or_has_control_characters_is_refused() {
        run_as("com.example.notes", &Arc::default());

        for key in ["", "a\nb", "a\0", &"a".repeat(MAX_KEY_BYTES + 1)] {
            assert_eq!(kv().set(key, 1).unwrap_err().kind(), ErrorKind::Usage);
            assert_eq!(kv().get::<i64>(key).unwrap_err().kind(), ErrorKind::Usage);
            assert_eq!(kv().remove(key).unwrap_err().kind(), ErrorKind::Usage);
        }

        kv().set(&"ü".repeat(MAX_KEY_BYTES / 2), 1).unwrap();
    }
}
