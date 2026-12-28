//! Secrets in the cookies of the page.

use super::cookies::PageCookies;
use crate::storage::web::{CookieJar, cookie_of_secret, secret_of_cookies};
use crate::storage::{AppId, Reply, Secret, SecretError, SecretStore};
use elg_core::Error;

#[derive(Debug, Default)]
pub(super) struct CookieSecrets {
    cookies: PageCookies,
}

impl SecretStore for CookieSecrets {
    fn get(&self, app: &AppId, key: &str, reply: Reply<Result<Option<Secret>, SecretError>>) {
        let secret = self
            .cookies
            .all()
            .map_err(blocked)
            .and_then(|cookies| secret_of_cookies(cookies, app, key));

        reply.send(secret);
    }

    fn set(&self, app: &AppId, key: &str, secret: Secret, reply: Reply<Result<(), SecretError>>) {
        let cookie = cookie_of_secret(app, key, &secret);

        reply.send(self.cookies.set(&cookie).map_err(blocked));
    }

    fn remove(&self, app: &AppId, key: &str, reply: Reply<Result<(), SecretError>>) {
        let cookie = cookie_of_secret(app, key, &Secret::from(""));

        reply.send(self.cookies.remove(&cookie).map_err(blocked));
    }
}

/// A browser that gives the page no cookies has no place for a secret.
fn blocked(error: Error) -> SecretError {
    SecretError::Unavailable(error.message().to_owned())
}
