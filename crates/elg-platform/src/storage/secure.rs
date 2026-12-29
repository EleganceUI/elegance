//! The store of secrets that an app uses.

use super::answer::{Answer, Reply, answer};
use super::current::with_backend;
use super::{AppId, MAX_SECRET_BYTES, Secret, SecretError, SecretStore, Storage};
use elg_core::Error;

/// The longest key of a secret, in bytes. With it and the longest secret a cookie is still one that browsers take.
pub const MAX_SECRET_KEY_BYTES: usize = 128;

/// What a call of the secure storage answers.
pub type SecretAnswer<T> = Answer<Result<T, SecretError>>;

/// Secrets that are kept under a key: tokens, passwords and keys. [`secure`] gives it.
///
/// Every call answers later, because a keychain can ask the person first, and the app goes on meanwhile. The calls are
/// carried out one after the other, in their order.
#[derive(Debug, Clone)]
pub struct SecureStorage {
    /// Whose secrets they are; none for the app that the thread saves for.
    storage: Option<Storage>,
}

/// The secrets of the app, in what the system has for them: the Keychain on macOS, the Credential Manager on Windows,
/// the Secret Service on Linux (GNOME Keyring, KWallet), and cookies with `Secure`, `SameSite=Strict` and the prefix
/// `__Host-` on the web, which are weaker: see the guide.
///
/// Where there is none the answer is [`SecretError::Unavailable`], and nothing is saved in a less safe place instead.
///
/// ```no_run
/// # use elg_platform::storage::{self, SecretError};
/// # async fn sign_in(token: String) -> Result<(), SecretError> {
/// storage::secure().set("token", token).await?;
///
/// if let Some(token) = storage::secure().get("token").await? {
///     println!("{} bytes", token.expose().len());
/// }
/// # Ok(())
/// # }
/// ```
pub fn secure() -> SecureStorage {
    SecureStorage::of(None)
}

impl SecureStorage {
    pub(super) fn of(storage: Option<Storage>) -> Self {
        Self { storage }
    }

    /// The secret under `key`, and none where nothing was saved under it.
    pub fn get(&self, key: &str) -> SecretAnswer<Option<Secret>> {
        self.ask(key, |secrets, app, reply| secrets.get(app, key, reply))
    }

    /// Saves `secret` under `key`, in place of the one it had.
    pub fn set(&self, key: &str, secret: impl Into<Secret>) -> SecretAnswer<()> {
        let secret = secret.into();

        self.ask(key, |secrets, app, reply| {
            if secret.expose().len() > MAX_SECRET_BYTES {
                reply.send(Err(SecretError::TooLarge));
            } else {
                secrets.set(app, key, secret, reply);
            }
        })
    }

    /// Removes `key` and its secret. A key that is not there is no error.
    pub fn remove(&self, key: &str) -> SecretAnswer<()> {
        self.ask(key, |secrets, app, reply| secrets.remove(app, key, reply))
    }

    /// Asks the store of the backend, or answers why it cannot be asked.
    fn ask<T: Send + 'static>(
        &self,
        key: &str,
        ask: impl FnOnce(&dyn SecretStore, &AppId, Reply<Result<T, SecretError>>),
    ) -> SecretAnswer<T> {
        let (reply, answer) = answer(Err(SecretError::Failed(Error::platform(
            "the secure storage stopped before it answered",
        ))));
        let mut reply = Some(reply);

        let asked = check_key(key).and_then(|()| {
            with_backend(self.storage.as_ref(), |backend, app| {
                if let Some(reply) = reply.take() {
                    match backend.secrets() {
                        Some(secrets) => ask(secrets, app, reply),
                        None => reply.send(Err(SecretError::Unavailable(
                            "the secure storage is not supported on this platform".to_owned(),
                        ))),
                    }
                }

                Ok(())
            })
        });

        if let (Err(error), Some(reply)) = (asked, reply) {
            reply.send(Err(error.into()));
        }

        answer
    }
}

fn check_key(key: &str) -> elg_core::Result<()> {
    if key.is_empty() || key.len() > MAX_SECRET_KEY_BYTES || key.contains(char::is_control) {
        return Err(Error::usage(format!(
            "the key of a secret has 1 to {MAX_SECRET_KEY_BYTES} bytes and no control characters"
        )));
    }

    Ok(())
}
