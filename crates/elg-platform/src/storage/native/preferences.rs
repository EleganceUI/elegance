//! The preferences of an app on macOS: what `UserDefaults` keeps, in `~/Library/Preferences/<id>.plist`.
//!
//! They are reached by the functions of Core Foundation that `UserDefaults` is made of, because these name the app
//! whose preferences are meant. `UserDefaults` finds the values of the system under the same calls, and refuses to be
//! made for the id that is the program's own, which it is in a bundle and is not under `cargo run`.
//!
//! They are found by the id as the app wrote it, as `UserDefaults` finds those of a bundle. So on a disk that tells
//! upper and lower case apart, an app that changes those of its id may not find what it saved before.
//!
//! AppKit and the system keep values of their own there (the frames of windows, the language of the app), so the keys
//! of an app have a prefix.

use crate::storage::{AppId, KeyValues, Value};
use elg_core::{Error, ErrorKind, Result};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFNumber, CFPreferencesCopyKeyList, CFPreferencesCopyValue,
    CFPreferencesSetValue, CFPreferencesSynchronize, CFRetained, CFString, CFType, Type,
    kCFPreferencesAnyHost, kCFPreferencesCurrentUser,
};

const PREFIX: &str = "storage.";

/// The preferences of apps, for the person who runs this.
pub struct Preferences {
    _private: (),
}

impl Preferences {
    pub fn of_user() -> Self {
        Self { _private: () }
    }
}

/// The preferences that one app has for this person on every machine they use.
struct Domain {
    app: CFRetained<CFString>,
    user: &'static CFString,
    host: &'static CFString,
}

impl Domain {
    fn of(app: &AppId) -> Self {
        // SAFETY: constants of Core Foundation, which are there from when it is loaded and never change.
        let (user, host) = unsafe { (kCFPreferencesCurrentUser, kCFPreferencesAnyHost) };

        Self {
            app: CFString::from_str(app.as_str()),
            user,
            host,
        }
    }

    fn put(&self, name: &str, value: Option<&CFType>) {
        let name = CFString::from_str(name);

        // SAFETY: the value is a string, a number, a boolean or data, which a property list may have.
        unsafe { CFPreferencesSetValue(&name, value, &self.app, self.user, self.host) };
    }

    /// Hands over what was put. It is false where the system does not take it: where the disk is full, or the app is in
    /// a sandbox and the id is not its own.
    fn hand_over(&self) -> Result<()> {
        if CFPreferencesSynchronize(&self.app, self.user, self.host) {
            return Ok(());
        }

        Err(Error::new(
            ErrorKind::Platform,
            "macOS did not save the preferences of the app",
        ))
    }

    /// The names of the values that apps saved here, with the prefix.
    fn names(&self) -> Vec<String> {
        let Some(names) = CFPreferencesCopyKeyList(&self.app, self.user, self.host) else {
            return Vec::new();
        };
        // SAFETY: what is in an array of Core Foundation is an object of it.
        let names: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(names) };

        names
            .iter()
            .filter_map(|name| name.downcast_ref::<CFString>().map(ToString::to_string))
            .filter(|name| name.starts_with(PREFIX))
            .collect()
    }
}

fn name_of(key: &str) -> String {
    format!("{PREFIX}{key}")
}

impl KeyValues for Preferences {
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Value>> {
        let domain = Domain::of(app);
        let name = CFString::from_str(&name_of(key));

        let Some(value) = CFPreferencesCopyValue(&name, &domain.app, domain.user, domain.host)
        else {
            return Ok(None);
        };

        from_property(&value).map(Some).ok_or_else(|| {
            Error::new(
                ErrorKind::Resource,
                format!("what the preferences of the app have under {key:?} is not a value of the storage"),
            )
        })
    }

    fn set(&self, app: &AppId, key: &str, value: &Value) -> Result<()> {
        let domain = Domain::of(app);

        domain.put(&name_of(key), Some(&to_property(value)));
        domain.hand_over()
    }

    fn remove(&self, app: &AppId, key: &str) -> Result<()> {
        let domain = Domain::of(app);

        domain.put(&name_of(key), None);
        domain.hand_over()
    }

    fn keys(&self, app: &AppId) -> Result<Vec<String>> {
        Ok(Domain::of(app)
            .names()
            .iter()
            .map(|name| name[PREFIX.len()..].to_owned())
            .collect())
    }

    fn clear(&self, app: &AppId) -> Result<()> {
        let domain = Domain::of(app);

        for name in domain.names() {
            domain.put(&name, None);
        }

        domain.hand_over()
    }
}

fn to_property(value: &Value) -> CFRetained<CFType> {
    match value {
        Value::Text(text) => CFString::from_str(text).into(),
        Value::Integer(integer) => CFNumber::new_i64(*integer).into(),
        Value::Number(number) => CFNumber::new_f64(*number).into(),
        Value::Bool(value) => CFBoolean::new(*value).retain().into(),
        Value::Bytes(bytes) => CFData::from_bytes(bytes).into(),
    }
}

/// Reads a value of a property list, or nothing for one that no store writes, such as a date.
fn from_property(value: &CFType) -> Option<Value> {
    if let Some(text) = value.downcast_ref::<CFString>() {
        return Some(Value::Text(text.to_string()));
    }

    if let Some(value) = value.downcast_ref::<CFBoolean>() {
        return Some(Value::Bool(value.as_bool()));
    }

    if let Some(bytes) = value.downcast_ref::<CFData>() {
        return Some(Value::Bytes(bytes.to_vec()));
    }

    let number = value.downcast_ref::<CFNumber>()?;

    if number.is_float_type() {
        number.as_f64().map(Value::Number)
    } else {
        number.as_i64().map(Value::Integer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app of a test, whose preferences go when the test ends however it ends.
    struct TestApp(AppId);

    impl TestApp {
        fn new(name: &str) -> Self {
            let id = format!("com.eleganceui.test.{name}-{}", std::process::id());

            Self(AppId::new(&id).unwrap())
        }
    }

    /// What AppKit keeps where a window was under. Not `AppleLanguages`, which macOS keeps for no app that it does not
    /// know.
    const OF_APPKIT: &str = "NSWindow Frame main";

    impl Drop for TestApp {
        fn drop(&mut self) {
            let domain = Domain::of(&self.0);

            domain.put(OF_APPKIT, None);

            let _ = Preferences::of_user().clear(&self.0);
        }
    }

    #[test]
    fn every_value_is_read_back_as_it_was() {
        let app = TestApp::new("values");
        let store = Preferences::of_user();

        for value in [
            Value::Text("a\n\"ü\" 🙂".to_owned()),
            Value::Integer(i64::MIN),
            Value::Integer(1),
            Value::Number(240.0),
            Value::Number(0.1),
            Value::Bool(true),
            Value::Bool(false),
            Value::Bytes(vec![0, 1, 255]),
            Value::Bytes(Vec::new()),
        ] {
            store.set(&app.0, "value", &value).unwrap();

            assert_eq!(store.get(&app.0, "value").unwrap(), Some(value));
        }

        store.remove(&app.0, "value").unwrap();

        assert_eq!(store.get(&app.0, "value").unwrap(), None);
    }

    #[test]
    fn the_values_of_the_system_and_of_other_apps_are_not_seen_and_stay() {
        let app = TestApp::new("mine");
        let other = TestApp::new("other");
        let store = Preferences::of_user();
        let frame = CFString::from_str("0 0 800 600 0 0 1440 900 ");

        Domain::of(&app.0).put(OF_APPKIT, Some(&frame));
        store.set(&app.0, "theme", &"dark".into()).unwrap();
        store.set(&other.0, "theme", &"light".into()).unwrap();

        assert_eq!(store.keys(&app.0).unwrap(), ["theme"]);
        assert_eq!(store.get(&app.0, OF_APPKIT).unwrap(), None);

        store.clear(&app.0).unwrap();

        let domain = Domain::of(&app.0);

        assert!(store.keys(&app.0).unwrap().is_empty());
        assert!(
            CFPreferencesCopyValue(
                &CFString::from_str(OF_APPKIT),
                &domain.app,
                domain.user,
                domain.host
            )
            .is_some()
        );
        assert_eq!(store.get(&other.0, "theme").unwrap(), Some("light".into()));
    }

    #[test]
    fn a_value_that_no_store_writes_is_an_error() {
        let app = TestApp::new("odd");
        let store = Preferences::of_user();
        let list = CFArray::<CFString>::from_retained_objects(&[CFString::from_str("a")]);

        Domain::of(&app.0).put(&name_of("list"), Some(&list));

        let error = store.get(&app.0, "list").unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Resource);
    }
}
