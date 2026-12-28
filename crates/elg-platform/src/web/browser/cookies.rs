//! The cookies of the page, through `document.cookie`.

use super::dom::{self, js_error};
use crate::storage::web::{
    Cookie, CookieJar, Expiry, cookie_to_header, cookies_from_header, is_sent_to,
};
use elg_core::{Error, ErrorKind, Result};
use std::time::Duration;
use wasm_bindgen::JsCast;
use web_sys::HtmlDocument;

#[derive(Debug, Default)]
pub(super) struct PageCookies;

impl CookieJar for PageCookies {
    fn all(&self) -> Result<Vec<(String, String)>> {
        let text = page()?
            .cookie()
            .map_err(|error| js_error("the browser does not give this page its cookies", error))?;

        Ok(cookies_from_header(&text))
    }

    fn set(&self, cookie: &Cookie) -> Result<()> {
        write(cookie)?;

        if !is_seen(cookie)? {
            return Ok(());
        }

        let taken = self
            .all()?
            .iter()
            .any(|(name, value)| *name == cookie.name && *value == cookie.value);

        // Asked after it was read: one that is over in a moment can be so by then.
        if taken || is_over(cookie) {
            return Ok(());
        }

        // Without the value, which can be a secret.
        Err(Error::new(
            ErrorKind::Platform,
            format!(
                "the browser did not take the cookie {:?}: it blocks cookies, the page is not of its domain or not \
                 secure, or a server set one of this name that a page cannot change",
                cookie.name
            ),
        ))
    }

    fn remove(&self, cookie: &Cookie) -> Result<()> {
        write(&cookie.clone().max_age(Duration::ZERO))
    }
}

fn page() -> Result<HtmlDocument> {
    dom::document()?
        .dyn_into()
        .map_err(|_| Error::new(ErrorKind::Platform, "the page is not one of HTML"))
}

fn write(cookie: &Cookie) -> Result<()> {
    page()?
        .set_cookie(&cookie_to_header(cookie))
        .map_err(|error| js_error("the browser does not let this page set cookies", error))
}

/// Whether the page sees a cookie of this path, if it was set.
fn is_seen(cookie: &Cookie) -> Result<bool> {
    let path = dom::window()?
        .location()
        .pathname()
        .map_err(|error| js_error("the page has no address", error))?;

    Ok(is_sent_to(&cookie.path, &path))
}

/// Whether the cookie is over by now, as one is that is set to remove another. Its date is in whole seconds, as the
/// browser was given it.
fn is_over(cookie: &Cookie) -> bool {
    match cookie.expiry {
        Expiry::Session => false,
        Expiry::After(age) => age.as_secs() == 0,
        Expiry::At(time) => time
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(true, |since| {
                since.as_secs() as f64 * 1000.0 <= js_sys::Date::now()
            }),
    }
}
