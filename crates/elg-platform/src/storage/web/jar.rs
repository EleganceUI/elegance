//! The cookies of the page, for an app.

use super::Cookie;
use crate::storage::StorageBackend;
use crate::storage::current::with_any_backend;
use elg_core::{Error, ErrorKind, Result};

/// What a browser, or a test, gives for cookies. Those that it is given to set were checked.
pub trait CookieJar: Send + Sync {
    /// The names and values of the cookies that the page sees.
    fn all(&self) -> Result<Vec<(String, String)>>;

    /// Sets `cookie`, and says so where the browser did not take it.
    fn set(&self, cookie: &Cookie) -> Result<()>;

    /// Removes the cookie of the name, the path and the domain of `cookie`.
    fn remove(&self, cookie: &Cookie) -> Result<()>;
}

/// The cookies of the page that the app is in. [`cookies`] gives it.
///
/// A page sees the names and the values of cookies, and not what else they were set with. It does not see those that a
/// server set with `HttpOnly`.
#[derive(Debug, Clone, Copy)]
pub struct Cookies {
    _private: (),
}

/// The cookies of the page. They are the one storage of a browser that a server sees too: use them for what is shared
/// with it, such as a language or a theme, and [`kv`](crate::storage::kv) for all else. Every call is an error of the
/// kind [`ErrorKind::Platform`] where there is no browser.
///
/// They need no id of the app: a name is used as it is, so that a server finds it.
pub fn cookies() -> Cookies {
    Cookies { _private: () }
}

impl Cookies {
    /// The value of the cookie `name`, and none where the page sees no such cookie. Of several, with other paths, it is
    /// the one that the browser gives first, which is that of the longest path.
    pub fn get(&self, name: &str) -> Result<Option<String>> {
        let all = self.all()?;

        Ok(all
            .into_iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value))
    }

    /// The names and the values of all the cookies that the page sees, in the order of the browser.
    pub fn all(&self) -> Result<Vec<(String, String)>> {
        with_jar(|jar| jar.all())
    }

    /// Sets `cookie`, in place of one of the same name, path and domain.
    ///
    /// A combination that browsers refuse is an [`ErrorKind::Usage`] error, such as [`SameSite::None`](super::SameSite)
    /// without `secure`. A browser drops a cookie that it does not take without a word, as where the person blocks
    /// cookies, so it is read back, and one that is not there is an [`ErrorKind::Platform`] error. That cannot be told
    /// of a cookie whose path the page is not under.
    pub fn set(&self, cookie: Cookie) -> Result<()> {
        with_jar(|jar| {
            cookie.check()?;
            jar.set(&cookie)
        })
    }

    /// Removes a cookie. It needs the path and the domain that it was set with: `remove("theme")` removes one that has
    /// the path `/` and no domain, and `remove(Cookie::new("theme", "").path("/app"))` one of that path. One that is
    /// partitioned is another cookie than one that is not, and is named by a `Cookie` too. A browser does not say whether
    /// there was one.
    pub fn remove(&self, cookie: impl Into<Cookie>) -> Result<()> {
        let mut cookie = cookie.into();

        cookie.value.clear();
        // Without it a browser refuses even to remove a cookie of these names, or one that is partitioned.
        cookie.secure |=
            cookie.partitioned || cookie.has_prefix("__Secure-") || cookie.has_prefix("__Host-");

        with_jar(|jar| {
            cookie.check()?;
            jar.remove(&cookie)
        })
    }
}

fn with_jar<R>(ask: impl FnOnce(&dyn CookieJar) -> Result<R>) -> Result<R> {
    with_any_backend(|backend: &dyn StorageBackend| {
        let jar = backend.cookies().ok_or_else(|| {
            Error::new(
                ErrorKind::Platform,
                "cookies are not supported on this platform",
            )
        })?;

        ask(jar)
    })
}
