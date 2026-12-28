//! The keychain of this system, asked on a thread of its own.

use super::worker::Worker;
use crate::storage::{AppId, Reply, Secret, SecretError, SecretStore};
use std::sync::Arc;

#[cfg(windows)]
use super::credentials::CredentialManager as SystemKeychain;
#[cfg(target_os = "macos")]
use super::keychain::MacKeychain as SystemKeychain;
#[cfg(target_os = "linux")]
use super::secret_service::SecretService as SystemKeychain;

/// What keeps secrets on a system. A call returns once it is done, which can take until the person has answered.
pub(super) trait Keychain: Send + Sync + 'static {
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Secret>, SecretError>;

    fn set(&self, app: &AppId, key: &str, secret: &Secret) -> Result<(), SecretError>;

    fn remove(&self, app: &AppId, key: &str) -> Result<(), SecretError>;
}

/// The secrets of the person who runs this.
pub(super) struct NativeSecrets {
    keychain: Arc<SystemKeychain>,
    worker: Worker,
}

impl NativeSecrets {
    pub(super) fn of_user() -> Self {
        Self {
            keychain: Arc::default(),
            worker: Worker::new("Elegance secrets"),
        }
    }

    fn ask<T: Send + 'static>(
        &self,
        app: &AppId,
        key: &str,
        reply: Reply<Result<T, SecretError>>,
        ask: impl FnOnce(&SystemKeychain, &AppId, &str) -> Result<T, SecretError> + Send + 'static,
    ) {
        let (keychain, app, key) = (self.keychain.clone(), app.clone(), key.to_owned());

        self.worker
            .run(move || reply.send(ask(&keychain, &app, &key)));
    }
}

impl SecretStore for NativeSecrets {
    fn get(&self, app: &AppId, key: &str, reply: Reply<Result<Option<Secret>, SecretError>>) {
        self.ask(app, key, reply, |keychain, app, key| keychain.get(app, key));
    }

    fn set(&self, app: &AppId, key: &str, secret: Secret, reply: Reply<Result<(), SecretError>>) {
        self.ask(app, key, reply, move |keychain, app, key| {
            keychain.set(app, key, &secret)
        });
    }

    fn remove(&self, app: &AppId, key: &str, reply: Reply<Result<(), SecretError>>) {
        self.ask(app, key, reply, |keychain, app, key| {
            keychain.remove(app, key)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p elg-platform --features system -- --ignored keychain` runs it on a machine with a keychain.
    #[test]
    #[ignore = "it writes to the keychain of the person who runs it, and removes what it wrote"]
    fn the_keychain_of_this_system_keeps_a_secret_until_it_is_removed() {
        let app = AppId::new("com.eleganceui.keychain-test").unwrap();
        let other = AppId::new("com.eleganceui.keychain-test.other").unwrap();
        let keychain = NativeSecrets::of_user().keychain;
        let largest = Secret::from("ü".repeat(crate::storage::MAX_SECRET_BYTES / 2));

        keychain.remove(&app, "Token").unwrap();
        keychain.remove(&app, "token").unwrap();

        keychain.set(&app, "token", &"first".into()).unwrap();
        keychain.set(&app, "token", &largest).unwrap();

        assert_eq!(keychain.get(&app, "token"), Ok(Some(largest)));
        assert_eq!(keychain.get(&app, "Token"), Ok(None));
        assert_eq!(keychain.get(&other, "token"), Ok(None));

        keychain.remove(&app, "token").unwrap();

        assert_eq!(keychain.get(&app, "token"), Ok(None));
    }
}
