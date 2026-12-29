//! What an app saves: values under a key, kept where each system keeps the settings of its apps.
//!
//! What an app calls is here ([`kv`], [`session`], and [`secure`] for secrets), with every rule that is the same on each system: which
//! names and keys are taken, and what a value is. What keeps the values is a [`StorageBackend`], which the
//! system gives ([`system_storage_backend`](crate::system_storage_backend)) or a test.
//!
//! [`database`] has the records of an app that has many, in a module of its own.
//!
//! What one platform alone has is in a module of its own, which is in every build: [`web`] has the cookies of a page.
//!
//! Everything is saved under the [`AppId`] of the app. The functions are for the thread that gave the app its id: the
//! UI thread, before the app runs as well, so that what was saved can say how its first window looks. A [`Storage`] is
//! for every other thread, and for a program that has no app.

mod answer;
mod app_id;
mod backend;
mod current;
pub mod database;
mod folder;
mod handle;
mod memory;
mod no_folder;
mod secret;
mod secure;
mod store;
mod text;
mod value;
pub mod web;

#[cfg(feature = "system")]
pub mod native;

pub use answer::{Answer, Reply, answer};
pub use app_id::AppId;
pub use backend::{KeyValues, SecretStore, StorageBackend};
pub use current::{AppStorage, current_storage, end_session, use_storage};
pub use folder::user_data_root;
pub use handle::Storage;
pub use memory::MemoryValues;
pub use secret::{MAX_SECRET_BYTES, Secret, SecretError};
pub use secure::{MAX_SECRET_KEY_BYTES, SecretAnswer, SecureStorage, secure};
pub use store::{KeyValueStore, MAX_KEY_BYTES, kv, session};
pub use text::{value_from_text, value_to_text};
pub use value::{FromValue, Value};
