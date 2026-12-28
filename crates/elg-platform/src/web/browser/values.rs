//! The values of apps in the storage of the browser: `localStorage` for what is saved, and `sessionStorage`, which
//! belongs to one tab and is there after the page is loaded again.
//!
//! Every app on an origin has the same storage, so a key has the id of its app in front, as `com.example.notes/theme`.
//! An id has no slash, so the keys of one app are never those of another.

use super::cookies::PageCookies;
use super::dom;
use super::secrets::CookieSecrets;
use crate::storage::web::CookieJar;
use crate::storage::{
    AppId, KeyValues, SecretStore, StorageBackend, Value, value_from_text, value_to_text,
};
use elg_core::{Error, ErrorKind, Result};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{DomException, Storage};

/// The storage of the browser that the page is in.
#[derive(Debug, Default)]
pub struct WebStorage {
    saved: BrowserValues<false>,
    session: BrowserValues<true>,
    cookies: PageCookies,
    secrets: CookieSecrets,
    #[cfg(feature = "database")]
    databases: super::database::IndexedDatabases,
}

impl StorageBackend for WebStorage {
    fn saved(&self) -> &dyn KeyValues {
        &self.saved
    }

    fn session(&self) -> &dyn KeyValues {
        &self.session
    }

    #[cfg(feature = "database")]
    fn databases(&self) -> Option<&dyn crate::storage::database::DatabaseBackend> {
        Some(&self.databases)
    }

    fn secrets(&self) -> Option<&dyn SecretStore> {
        Some(&self.secrets)
    }

    fn cookies(&self) -> Option<&dyn CookieJar> {
        Some(&self.cookies)
    }
}

/// One of the two storages of the browser: that of the tab where `SESSION` says so.
#[derive(Debug, Default)]
struct BrowserValues<const SESSION: bool>;

impl<const SESSION: bool> BrowserValues<SESSION> {
    /// The storage, asked for each time: a browser that blocks it says so here, and a person can block it at any time.
    fn storage(&self) -> Result<Storage> {
        let window = dom::window()?;
        let storage = if SESSION {
            window.session_storage()
        } else {
            window.local_storage()
        };

        storage
            .map_err(|error| refused("the browser blocks the storage of this page", &error))?
            .ok_or_else(|| Error::new(ErrorKind::Platform, "the page has no storage"))
    }

    /// The names of the values of `app`, as the storage has them.
    fn names(&self, storage: &Storage, app: &AppId) -> Result<Vec<String>> {
        let prefix = name_of(app, "");
        let count = storage.length().map_err(unreadable)?;
        let mut names = Vec::new();

        for at in 0..count {
            // Gone where another tab removed one since they were counted.
            let Some(name) = storage.key(at).map_err(unreadable)? else {
                break;
            };

            if name.starts_with(&prefix) {
                names.push(name);
            }
        }

        Ok(names)
    }
}

impl<const SESSION: bool> KeyValues for BrowserValues<SESSION> {
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Value>> {
        let text = self
            .storage()?
            .get_item(&name_of(app, key))
            .map_err(unreadable)?;

        text.map(|text| {
            value_from_text(&text).ok_or_else(|| {
                Error::new(
                    ErrorKind::Resource,
                    format!(
                        "what the browser's storage has under {key:?} is not a value of the app"
                    ),
                )
            })
        })
        .transpose()
    }

    fn set(&self, app: &AppId, key: &str, value: &Value) -> Result<()> {
        self.storage()?
            .set_item(&name_of(app, key), &value_to_text(value))
            .map_err(|error| {
                let full = error
                    .dyn_ref::<DomException>()
                    .is_some_and(|error| error.name() == "QuotaExceededError");

                refused(
                    if full {
                        "the browser's storage for this site is full"
                    } else {
                        "the browser did not save the value"
                    },
                    &error,
                )
            })
    }

    fn remove(&self, app: &AppId, key: &str) -> Result<()> {
        self.storage()?
            .remove_item(&name_of(app, key))
            .map_err(|error| refused("the browser did not remove the value", &error))
    }

    fn keys(&self, app: &AppId) -> Result<Vec<String>> {
        let prefix = name_of(app, "").len();
        let names = self.names(&self.storage()?, app)?;

        Ok(names.iter().map(|name| name[prefix..].to_owned()).collect())
    }

    fn clear(&self, app: &AppId) -> Result<()> {
        let storage = self.storage()?;

        for name in self.names(&storage, app)? {
            storage
                .remove_item(&name)
                .map_err(|error| refused("the browser did not remove the value", &error))?;
        }

        Ok(())
    }
}

fn name_of(app: &AppId, key: &str) -> String {
    format!("{}/{key}", app.folded())
}

fn unreadable(error: JsValue) -> Error {
    refused("the browser's storage can't be read", &error)
}

fn refused(what: &str, error: &JsValue) -> Error {
    dom::js_error(what, error.clone())
}
