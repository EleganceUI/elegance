//! A secret as a cookie: `__Host-elg-<id>~<key>`, with the text in base64.

use super::{Cookie, SameSite};
use crate::storage::text::{from_base64, to_base64};
use crate::storage::{AppId, Secret, SecretError};
use elg_core::Error;
use std::fmt::Write;
use std::time::Duration;

/// The longest that a browser keeps a cookie (Chrome's limit).
const LONGEST: Duration = Duration::from_secs(400 * 24 * 60 * 60);

/// The cookie that keeps `secret`. The text is in base64, which makes any text a third longer: percent-encoded, one that
/// is as long as a secret may be could be three times as long, and no cookie any more.
pub fn cookie_of_secret(app: &AppId, key: &str, secret: &Secret) -> Cookie {
    Cookie::new(name_of(app, key), to_base64(secret.expose().as_bytes()))
        .max_age(LONGEST)
        .same_site(SameSite::Strict)
        .secure(true)
}

/// The secret under `key` among the cookies of the page.
pub fn secret_of_cookies(
    cookies: Vec<(String, String)>,
    app: &AppId,
    key: &str,
) -> Result<Option<Secret>, SecretError> {
    let name = name_of(app, key);
    let Some((_, value)) = cookies.into_iter().find(|(known, _)| *known == name) else {
        return Ok(None);
    };

    // A server can set a cookie of any name, so it may be one that nobody here wrote.
    from_base64(&value)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|text| Some(Secret::from(text)))
        .ok_or_else(|| Error::resource(format!("the cookie {name:?} has no secret")).into())
}

/// The name of the cookie. An id has no `~`, so the keys of one app are never those of another, and what a name cannot
/// have is percent-encoded. What is before the id keeps one that begins with `http-` from making the prefix
/// `__Host-Http-`, which browsers take from servers alone.
fn name_of(app: &AppId, key: &str) -> String {
    let mut name = format!("__Host-elg-{}~", app.folded());

    for byte in key.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._".contains(&byte) {
            name.push(char::from(byte));
        } else {
            let _ = write!(name, "%{byte:02X}");
        }
    }

    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::web::{cookie_to_header, cookies_from_header};
    use crate::storage::{MAX_SECRET_BYTES, MAX_SECRET_KEY_BYTES};

    /// The cookies of a page that has this one.
    fn seen(cookie: &Cookie) -> Vec<(String, String)> {
        cookies_from_header(cookie_to_header(cookie).split("; ").next().unwrap())
    }

    #[test]
    fn a_secret_is_a_cookie_of_this_host_alone_and_is_read_back() {
        let app = AppId::new("com.Example.Notes").unwrap();
        let secret = Secret::from("a; b=\"ü\"\n🙂");
        let cookie = cookie_of_secret(&app, "api token/ü", &secret);

        assert_eq!(cookie.check(), Ok(()));
        assert_eq!(
            cookie.name,
            "__Host-elg-com.example.notes~api%20token%2F%C3%BC"
        );
        assert_eq!(
            secret_of_cookies(seen(&cookie), &app, "api token/ü"),
            Ok(Some(secret))
        );
        assert_eq!(secret_of_cookies(seen(&cookie), &app, "api"), Ok(None));
    }

    #[test]
    fn an_id_makes_no_prefix_that_browsers_keep_for_servers() {
        let app = AppId::new("Http-client.example").unwrap();

        assert_eq!(cookie_of_secret(&app, "a", &"b".into()).check(), Ok(()));
    }

    #[test]
    fn the_largest_secret_under_the_longest_key_is_one_that_browsers_take() {
        let app = AppId::new(&format!("com.{}", "a".repeat(151))).unwrap();
        let key = "é".repeat(MAX_SECRET_KEY_BYTES / 2);
        let secret = Secret::from("ü".repeat(MAX_SECRET_BYTES / 2));

        assert_eq!(cookie_of_secret(&app, &key, &secret).check(), Ok(()));
    }

    #[test]
    fn a_cookie_that_nobody_here_wrote_is_an_error_that_does_not_tell_it() {
        let app = AppId::new("com.example.notes").unwrap();
        let cookies = vec![(
            "__Host-elg-com.example.notes~a".to_owned(),
            "h&nter2".to_owned(),
        )];
        let error = secret_of_cookies(cookies, &app, "a").unwrap_err();

        assert!(!format!("{error} {error:?}").contains("h&nter2"));
    }
}
