//! A cookie, and the rules that browsers have for one.

use elg_core::{Error, ErrorKind, Result};
use std::time::{Duration, SystemTime};

/// The most bytes that browsers take for the name and the value together.
const MAX_BYTES: usize = 4096;
/// The most bytes that browsers take for one attribute: they leave out a longer one, and take the rest.
const MAX_ATTRIBUTE_BYTES: usize = 1024;

/// To which requests a browser adds a cookie, by where they come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SameSite {
    /// Those that the pages of the site make.
    Strict,
    /// Those as well that open a page of the site from another one, by a link.
    #[default]
    Lax,
    /// All, those that pages of other sites make included. It asks for [`Cookie::secure`].
    None,
}

/// How long a browser keeps a cookie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Expiry {
    /// Until the browser is closed. Many browsers that open the tabs of the last time again bring it back too.
    #[default]
    Session,
    /// For so long from when it is set.
    After(Duration),
    /// Until this time.
    At(SystemTime),
}

/// A cookie to set: a name, a value, and what the browser does with it.
///
/// ```no_run
/// # use elg_platform::storage::web::{Cookie, cookies};
/// # use std::time::Duration;
/// # fn main() -> Result<(), elg_core::Error> {
/// let month = Duration::from_secs(30 * 24 * 60 * 60);
///
/// cookies().set(Cookie::new("theme", "dark").max_age(month))?;
/// # Ok(())
/// # }
/// ```
///
/// There is no `HttpOnly`: only a server can set a cookie that the scripts of the page cannot read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cookie {
    /// Letters, digits and ``!#$%&'*+-.^_`|~``. It is used as it is, without the id of the app, so that a server finds it.
    pub name: String,
    /// Any text. What a cookie cannot hold is percent-encoded (`%20`).
    pub value: String,
    pub expiry: Expiry,
    /// The pages and requests that see it are those under this path: all of the site with `/`, which it is at first.
    pub path: String,
    /// The domain whose subdomains see it as well. None is the host of the page alone.
    pub domain: Option<String>,
    /// Whether it is sent over HTTPS alone, and can be set by a page that came over HTTPS alone (or from `localhost`,
    /// in most browsers).
    pub secure: bool,
    pub same_site: SameSite,
    /// Whether a page in a frame has it apart for each site that the frame is in. It asks for `secure`.
    pub partitioned: bool,
}

impl Cookie {
    /// A cookie for the whole site, that ends with the session of the browser and has `SameSite=Lax`.
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            expiry: Expiry::Session,
            path: "/".to_owned(),
            domain: None,
            secure: false,
            same_site: SameSite::Lax,
            partitioned: false,
        }
    }

    /// Keeps it for `age`. Browsers have a limit of their own: Chrome's is 400 days, and Safari's is seven days for a
    /// cookie that a page set.
    pub fn max_age(mut self, age: Duration) -> Self {
        self.expiry = Expiry::After(age);

        self
    }

    /// Keeps it until `time`, with the limits of [`max_age`](Self::max_age).
    ///
    /// For a time that is counted from now, use `max_age`: `SystemTime::now()` panics in a browser. A date of a server is
    /// `SystemTime::UNIX_EPOCH` and the time since.
    pub fn expires(mut self, time: SystemTime) -> Self {
        self.expiry = Expiry::At(time);

        self
    }

    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();

        self
    }

    pub fn domain(mut self, domain: impl Into<String>) -> Self {
        self.domain = Some(domain.into());

        self
    }

    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;

        self
    }

    pub fn same_site(mut self, same_site: SameSite) -> Self {
        self.same_site = same_site;

        self
    }

    pub fn partitioned(mut self, partitioned: bool) -> Self {
        self.partitioned = partitioned;

        self
    }

    /// Whether the name begins with `prefix`, for which a browser does not look at the case.
    pub(super) fn has_prefix(&self, prefix: &str) -> bool {
        self.name
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    }

    /// Checks what a browser would drop the cookie for without a word, or take for something else.
    pub(super) fn check(&self) -> Result<()> {
        if self.name.is_empty() || !self.name.bytes().all(is_token) {
            return Err(
                self.refused("its name has a character that the name of a cookie cannot have")
            );
        }

        if self.name.len() + super::header::encode(&self.value).len() > MAX_BYTES {
            return Err(self.refused("it is larger than the 4096 bytes that a browser takes"));
        }

        if !is_attribute(&self.path) || !self.path.starts_with('/') {
            return Err(
                self.refused("its path does not begin with '/', or cannot be the path of a cookie")
            );
        }

        if let Some(domain) = &self.domain
            && (domain.is_empty()
                || domain.len() > MAX_ATTRIBUTE_BYTES
                || !domain.bytes().all(is_host))
        {
            return Err(self.refused("its domain is not the name of a host"));
        }

        if self.same_site == SameSite::None && !self.secure {
            return Err(self.refused("SameSite=None needs Secure"));
        }

        if self.partitioned && !self.secure {
            return Err(self.refused("Partitioned needs Secure"));
        }

        self.check_prefix()
    }

    /// What the name promises to a server.
    fn check_prefix(&self) -> Result<()> {
        if self.has_prefix("__Http-") || self.has_prefix("__Host-Http-") {
            return Err(
                self.refused("a name with this prefix is for the cookies that a server sets")
            );
        }

        if self.has_prefix("__Secure-") && !self.secure {
            return Err(self.refused("the prefix __Secure- needs Secure"));
        }

        if self.has_prefix("__Host-") && (!self.secure || self.domain.is_some() || self.path != "/")
        {
            return Err(
                self.refused("the prefix __Host- needs Secure, the path \"/\" and no domain")
            );
        }

        Ok(())
    }

    /// The error of a cookie that breaks a rule. It has no part of the value, which can be a secret.
    fn refused(&self, why: &str) -> Error {
        Error::new(
            ErrorKind::Usage,
            format!("the cookie {:?} can't be set: {why}", self.name),
        )
    }
}

/// A cookie to [`remove`](super::Cookies::remove) that was set for the whole site and with no domain.
impl From<&str> for Cookie {
    fn from(name: &str) -> Self {
        Self::new(name, "")
    }
}

/// The characters of a name (`token` of RFC 9110).
fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

fn is_host(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.'
}

/// Whether `text` can be an attribute, and adds none of its own.
fn is_attribute(text: &str) -> bool {
    text.len() <= MAX_ATTRIBUTE_BYTES
        && text
            .bytes()
            .all(|byte| (b' '..=b'~').contains(&byte) && byte != b';')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secure(name: &str) -> Cookie {
        Cookie::new(name, "1").secure(true)
    }

    #[test]
    fn combinations_that_browsers_take_pass() {
        for cookie in [
            Cookie::new("theme", "dark"),
            Cookie::new("theme", "any text; even = this, \"quoted\" ü"),
            Cookie::new("theme", "").path("/app").domain("example.com"),
            secure("a").same_site(SameSite::None).partitioned(true),
            secure("__Secure-a").domain("example.com").path("/app"),
            secure("__Host-a").same_site(SameSite::Strict),
        ] {
            assert_eq!(cookie.check(), Ok(()), "{cookie:?}");
        }
    }

    #[test]
    fn combinations_that_browsers_drop_are_usage_errors() {
        for cookie in [
            Cookie::new("a", "1").same_site(SameSite::None),
            Cookie::new("a", "1").partitioned(true),
            Cookie::new("__Secure-a", "1"),
            Cookie::new("__secure-a", "1"),
            Cookie::new("__Host-a", "1"),
            secure("__Host-a").path("/app"),
            secure("__Host-a").domain("example.com"),
            secure("__Http-a"),
            secure("__Host-Http-a"),
        ] {
            assert_eq!(
                cookie.check().unwrap_err().kind(),
                ErrorKind::Usage,
                "{cookie:?}"
            );
        }
    }

    #[test]
    fn a_name_and_an_attribute_cannot_add_attributes_of_their_own() {
        for cookie in [
            Cookie::new("", "1"),
            Cookie::new("a=b", "1"),
            Cookie::new("a; Secure", "1"),
            Cookie::new("a\r\nb", "1"),
            Cookie::new("ä", "1"),
            Cookie::new("a", "1").path("/; Domain=example.com"),
            Cookie::new("a", "1").path("app"),
            Cookie::new("a", "1").path("/\n"),
            Cookie::new("a", "1").domain("example.com; Path=/"),
            Cookie::new("a", "1").domain(""),
        ] {
            assert!(cookie.check().is_err(), "{cookie:?}");
        }
    }

    #[test]
    fn a_cookie_that_is_too_large_as_it_is_written_is_refused_and_its_value_is_not_told() {
        assert_eq!(Cookie::new("a", "x".repeat(MAX_BYTES - 1)).check(), Ok(()));
        assert!(Cookie::new("a", "x".repeat(MAX_BYTES)).check().is_err());

        // Each of these takes six bytes.
        let error = Cookie::new("a", "ü".repeat(MAX_BYTES / 6 + 1))
            .check()
            .unwrap_err();

        assert!(!error.message().contains('ü'), "{error}");
    }
}
