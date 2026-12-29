//! Profile data stores (`WKWebsiteDataStore`), native cookie jar (`WKHTTPCookieStore`), and
//! browsing data cleanup for the macOS `WKWebView` backend.

use super::{
    MacOsState, WKWebsiteDataTypeCookies, WKWebsiteDataTypeDiskCache, WKWebsiteDataTypeFetchCache,
    WKWebsiteDataTypeIndexedDBDatabases, WKWebsiteDataTypeLocalStorage,
    WKWebsiteDataTypeMemoryCache, WKWebsiteDataTypeServiceWorkerRegistrations,
    WKWebsiteDataTypeSessionStorage,
};
use crate::webview::{
    CookieSameSite, CookiesCallback, WebViewCookie, WebViewDataKinds, WebViewError, WebViewProfile,
};
use block2::RcBlock;
use elg_core::log_warning;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject};
use objc2::{msg_send, sel};
use objc2_foundation::{
    NSArray, NSCopying, NSDate, NSDictionary, NSHTTPCookie, NSHTTPCookieDiscard,
    NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName, NSHTTPCookiePath,
    NSHTTPCookiePropertyKey, NSHTTPCookieSameSiteLax, NSHTTPCookieSameSitePolicy,
    NSHTTPCookieSameSiteStrict, NSHTTPCookieSecure, NSHTTPCookieValue, NSMutableDictionary, NSSet,
    NSString, NSURL, NSUUID, ns_string,
};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};

/// Derives a deterministic RFC 4122 version-5-shaped UUID from a sanitized named profile so
/// `WKWebsiteDataStore.dataStoreForIdentifier:` maps the same profile name to the same persistent
/// partition across launches.
pub(super) fn profile_uuid_bytes(name: &str) -> [u8; 16] {
    // Two independent FNV-1a 64-bit hashes with distinct seeds/salts produce 128 deterministic bits.
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0xaf63_dc4c_8601_ec8c;

    for &byte in b"elegance-webview-profile-v1:"
        .iter()
        .chain(name.as_bytes())
    {
        h1 ^= u64::from(byte);
        h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);

        h2 ^= u64::from(byte.wrapping_add(0x5a));
        h2 = h2.wrapping_mul(0x0000_0100_0000_01b3);
    }

    let mut bytes = [0_u8; 16];
    bytes[..8].copy_from_slice(&h1.to_be_bytes());
    bytes[8..].copy_from_slice(&h2.to_be_bytes());

    // Set RFC 4122 version 5 and variant 1 bits.
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

/// Resolves the `WKWebsiteDataStore` for `profile`.
pub(super) fn data_store_for_profile(
    profile: &WebViewProfile,
) -> Result<Retained<AnyObject>, WebViewError> {
    let store_class = AnyClass::get(c"WKWebsiteDataStore").ok_or_else(|| {
        WebViewError::Unavailable("WebKit WKWebsiteDataStore class is unavailable".to_owned())
    })?;

    // SAFETY: `WKWebsiteDataStore` class factory methods on the main thread.
    let store: Option<Retained<AnyObject>> = unsafe {
        match profile {
            WebViewProfile::Default => msg_send![store_class, defaultDataStore],
            WebViewProfile::Ephemeral => msg_send![store_class, nonPersistentDataStore],
            WebViewProfile::Named(name) => {
                let supports_named: Bool =
                    msg_send![store_class, respondsToSelector: sel!(dataStoreForIdentifier:)];
                if supports_named.as_bool() {
                    let uuid = NSUUID::from_bytes(profile_uuid_bytes(name));
                    msg_send![store_class, dataStoreForIdentifier: &*uuid]
                } else {
                    log_warning(
                        "webview: named WKWebsiteDataStore requires macOS 14+; falling back to default profile",
                    );
                    msg_send![store_class, defaultDataStore]
                }
            }
        }
    };

    store.ok_or_else(|| {
        WebViewError::Unavailable("failed to obtain WKWebsiteDataStore for profile".to_owned())
    })
}

/// Returns the `WKHTTPCookieStore` owned by `data_store`.
fn cookie_store_of(data_store: &AnyObject) -> Option<Retained<AnyObject>> {
    // SAFETY: `httpCookieStore` is a standard property on `WKWebsiteDataStore`.
    unsafe { msg_send![data_store, httpCookieStore] }
}

/// Converts a Foundation `NSHTTPCookie` into a platform-agnostic [`WebViewCookie`].
pub(super) fn from_ns_cookie(cookie: &NSHTTPCookie) -> WebViewCookie {
    let expires = if cookie.isSessionOnly() {
        None
    } else {
        cookie
            .expiresDate()
            .map(|date| date.timeIntervalSince1970().round() as i64)
    };

    let same_site = match cookie
        .sameSitePolicy()
        .map(|s| s.to_string().to_ascii_lowercase())
        .as_deref()
    {
        Some("strict") => CookieSameSite::Strict,
        Some("none") => CookieSameSite::None,
        _ => CookieSameSite::Lax,
    };

    WebViewCookie {
        name: cookie.name().to_string(),
        value: cookie.value().to_string(),
        domain: cookie.domain().to_string(),
        path: cookie.path().to_string(),
        expires,
        http_only: cookie.isHTTPOnly(),
        secure: cookie.isSecure(),
        same_site,
    }
}

/// Builds a Foundation `NSHTTPCookie` from a validated [`WebViewCookie`].
pub(super) fn to_ns_cookie(cookie: &WebViewCookie) -> Option<Retained<NSHTTPCookie>> {
    let dict: Retained<NSMutableDictionary<NSHTTPCookiePropertyKey, AnyObject>> =
        NSMutableDictionary::new();

    let insert_str = |key: &NSHTTPCookiePropertyKey, value: &str| {
        let ns_val = NSString::from_str(value);
        let key_ref: &ProtocolObject<dyn NSCopying> = ProtocolObject::from_ref(key);
        // SAFETY: `NSString` is a subclass of `NSObject`/`AnyObject` and `dict` retains it.
        unsafe {
            let obj: &AnyObject = &*(Retained::as_ptr(&ns_val).cast::<AnyObject>());
            dict.setObject_forKey(obj, key_ref);
        }
    };

    // SAFETY: Foundation `NSHTTPCookie*` property key constants are static `NSString`s.
    unsafe {
        insert_str(NSHTTPCookieName, &cookie.name);
        insert_str(NSHTTPCookieValue, &cookie.value);
        insert_str(NSHTTPCookieDomain, &cookie.domain);
        insert_str(NSHTTPCookiePath, &cookie.path);

        if let Some(expires) = cookie.expires {
            let date = NSDate::dateWithTimeIntervalSince1970(expires as f64);
            let obj: &AnyObject = &*(Retained::as_ptr(&date).cast::<AnyObject>());
            let key_ref: &ProtocolObject<dyn NSCopying> =
                ProtocolObject::from_ref(NSHTTPCookieExpires);
            dict.setObject_forKey(obj, key_ref);
        } else {
            insert_str(NSHTTPCookieDiscard, "TRUE");
        }

        if cookie.secure {
            insert_str(NSHTTPCookieSecure, "TRUE");
        }

        if cookie.http_only {
            insert_str(ns_string!("HttpOnly"), "TRUE");
        }

        let same_site_val: &NSString = match cookie.same_site {
            CookieSameSite::Lax => NSHTTPCookieSameSiteLax,
            CookieSameSite::Strict => NSHTTPCookieSameSiteStrict,
            CookieSameSite::None => ns_string!("None"),
        };
        let obj: &AnyObject = &*(same_site_val as *const NSString as *const AnyObject);
        let key_ref: &ProtocolObject<dyn NSCopying> =
            ProtocolObject::from_ref(NSHTTPCookieSameSitePolicy);
        dict.setObject_forKey(obj, key_ref);
    }

    let props: &NSDictionary<NSHTTPCookiePropertyKey, AnyObject> = &dict;
    // SAFETY: `props` contains valid `NSHTTPCookiePropertyKey` entries.
    unsafe { NSHTTPCookie::cookieWithProperties(props) }
}

/// Checks whether `cookie` matches the given target URL according to RFC 6265 domain, path, and
/// `Secure` scheme rules.
pub(super) fn cookie_matches_url(cookie: &WebViewCookie, url: &str) -> bool {
    let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return false;
    };

    let Some(host) = ns_url.host().map(|h| h.to_string().to_ascii_lowercase()) else {
        return false;
    };
    let scheme = ns_url
        .scheme()
        .map(|s| s.to_string().to_ascii_lowercase())
        .unwrap_or_default();
    let req_path = ns_url
        .path()
        .map(|p| p.to_string())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "/".to_owned());

    cookie_matches_parts(cookie, &scheme, &host, &req_path)
}

fn cookie_matches_parts(cookie: &WebViewCookie, scheme: &str, host: &str, req_path: &str) -> bool {
    if cookie.secure && !matches!(scheme, "https" | "wss") {
        return false;
    }

    if !domain_matches(&cookie.domain, host) {
        return false;
    }

    path_matches(&cookie.path, req_path)
}

fn normalize_domain(domain: &str) -> String {
    domain.trim().trim_start_matches('.').to_ascii_lowercase()
}

fn domain_matches(cookie_domain: &str, request_host: &str) -> bool {
    let host = request_host.to_ascii_lowercase();
    let raw = cookie_domain.trim().to_ascii_lowercase();
    if raw.is_empty() {
        return false;
    }

    let stripped = raw.trim_start_matches('.');
    if host == stripped {
        return true;
    }

    // Subdomain match: `example.com` or `.example.com` matches `sub.example.com`.
    host.ends_with(stripped)
        && host.len() > stripped.len()
        && host.as_bytes()[host.len() - stripped.len() - 1] == b'.'
}

fn path_matches(cookie_path: &str, request_path: &str) -> bool {
    if cookie_path.is_empty() || cookie_path == "/" {
        return true;
    }
    if request_path == cookie_path {
        return true;
    }
    if !request_path.starts_with(cookie_path) {
        return false;
    }
    cookie_path.ends_with('/') || request_path.as_bytes()[cookie_path.len()] == b'/'
}

/// Queries all cookies in `data_store`, optionally filtering by `url`.
pub(super) fn get_cookies(state: &Rc<MacOsState>, url: Option<&str>, on_result: CookiesCallback) {
    let Some(store) = cookie_store_of(&state.data_store) else {
        on_result(Err(WebViewError::Platform(
            "WKHTTPCookieStore is unavailable".to_owned(),
        )));
        return;
    };

    let weak_state: Weak<MacOsState> = Rc::downgrade(state);
    let url_filter = url.map(str::to_owned);
    let cb_cell = RefCell::new(Some(on_result));

    let block = RcBlock::new(move |ns_cookies: NonNull<NSArray<NSHTTPCookie>>| {
        let Some(cb) = cb_cell.borrow_mut().take() else {
            return;
        };
        if weak_state
            .upgrade()
            .is_none_or(|state| state.destroyed.get())
        {
            cb(Err(WebViewError::Detached));
            return;
        }

        // SAFETY: WebKit passes a valid `NSArray<NSHTTPCookie>` on the main thread.
        let array = unsafe { ns_cookies.as_ref() };
        let mut out = Vec::with_capacity(array.count());
        for cookie in array.iter() {
            let converted = from_ns_cookie(&cookie);
            if let Some(filter) = url_filter.as_deref()
                && !cookie_matches_url(&converted, filter)
            {
                continue;
            }
            out.push(converted);
        }

        cb(Ok(out));
    });

    // SAFETY: `getAllCookies:` invokes `block` on the main thread.
    unsafe {
        let _: () = msg_send![&store, getAllCookies: &*block];
    }
}

/// Inserts or updates `cookie` in `data_store`'s `WKHTTPCookieStore`.
pub(super) fn set_cookie(state: &Rc<MacOsState>, cookie: &WebViewCookie) {
    let Some(store) = cookie_store_of(&state.data_store) else {
        return;
    };
    let Some(ns_cookie) = to_ns_cookie(cookie) else {
        return;
    };

    // Track in-flight pre-navigation cookies so deferred initial navigation waits for them.
    let tracking_pre_nav = state.pending_initial_source.borrow().is_some();
    if tracking_pre_nav {
        state
            .pending_pre_nav_cookies
            .set(state.pending_pre_nav_cookies.get().saturating_add(1));
    }

    let weak_state = Rc::downgrade(state);
    let block = RcBlock::new(move || {
        if !tracking_pre_nav {
            return;
        }
        let Some(state) = weak_state.upgrade() else {
            return;
        };
        let remaining = state.pending_pre_nav_cookies.get().saturating_sub(1);
        state.pending_pre_nav_cookies.set(remaining);
        if remaining == 0 {
            state.maybe_start_initial_source();
        }
    });

    // SAFETY: `setCookie:completionHandler:` runs on the main thread.
    unsafe {
        let _: () = msg_send![&store, setCookie: &*ns_cookie, completionHandler: &*block];
    }
}

/// Deletes cookies matching `name`, `domain`, and `path`.
pub(super) fn delete_cookie(state: &Rc<MacOsState>, name: &str, domain: &str, path: &str) {
    let Some(store) = cookie_store_of(&state.data_store) else {
        return;
    };

    let target_name = name.to_owned();
    let target_domain = normalize_domain(domain);
    let target_path = path.to_owned();
    let weak_state = Rc::downgrade(state);
    let store_clone = store.clone();

    let block = RcBlock::new(move |ns_cookies: NonNull<NSArray<NSHTTPCookie>>| {
        if weak_state
            .upgrade()
            .is_none_or(|state| state.destroyed.get())
        {
            return;
        }

        // SAFETY: WebKit passes a valid `NSArray<NSHTTPCookie>` on the main thread.
        let array = unsafe { ns_cookies.as_ref() };
        for cookie in array.iter() {
            if cookie.name().to_string() == target_name
                && normalize_domain(&cookie.domain().to_string()) == target_domain
                && cookie.path().to_string() == target_path
            {
                let nil_block: *const AnyObject = std::ptr::null();
                // SAFETY: `deleteCookie:completionHandler:` accepts a nullable completion block.
                unsafe {
                    let _: () = msg_send![&store_clone, deleteCookie: &*cookie, completionHandler: nil_block];
                }
            }
        }
    });

    // SAFETY: `getAllCookies:` invokes `block` on the main thread.
    unsafe {
        let _: () = msg_send![&store, getAllCookies: &*block];
    }
}

/// Removes all cookies from `data_store`.
pub(super) fn clear_cookies(state: &Rc<MacOsState>) {
    clear_data(state, WebViewDataKinds::COOKIES);
}

/// Clears selected browsing data categories from `data_store`.
pub(super) fn clear_data(state: &Rc<MacOsState>, kinds: WebViewDataKinds) {
    if kinds.is_empty() {
        return;
    }

    let mut types: Vec<&'static NSString> = Vec::new();
    // SAFETY: static `NSString` constants exported by `WebKit.framework`.
    unsafe {
        if kinds.contains(WebViewDataKinds::COOKIES) {
            types.push(WKWebsiteDataTypeCookies);
        }
        if kinds.contains(WebViewDataKinds::CACHE) {
            types.push(WKWebsiteDataTypeDiskCache);
            types.push(WKWebsiteDataTypeMemoryCache);
            types.push(WKWebsiteDataTypeFetchCache);
        }
        if kinds.contains(WebViewDataKinds::STORAGE) {
            types.push(WKWebsiteDataTypeLocalStorage);
            types.push(WKWebsiteDataTypeSessionStorage);
            types.push(WKWebsiteDataTypeIndexedDBDatabases);
            types.push(WKWebsiteDataTypeServiceWorkerRegistrations);
        }
    }

    if types.is_empty() {
        return;
    }

    let data_types = NSSet::from_slice(&types);
    let since = NSDate::distantPast();
    let done = RcBlock::new(|| {});

    // SAFETY: `removeDataOfTypes:modifiedSince:completionHandler:` requires a non-null block.
    unsafe {
        let _: () = msg_send![
            &*state.data_store,
            removeDataOfTypes: &*data_types,
            modifiedSince: &*since,
            completionHandler: &*done
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_profile_uuid_is_deterministic_and_rfc4122_v5_shaped() {
        let a = profile_uuid_bytes("workspace-1");
        let b = profile_uuid_bytes("workspace-1");
        let c = profile_uuid_bytes("workspace-2");

        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a[6] >> 4, 5);
        assert_eq!(a[8] >> 6, 2);
    }

    #[test]
    fn cookie_url_matching_enforces_domain_path_and_secure_rules() {
        let c = WebViewCookie::new("sid", "v", ".example.com")
            .path("/app")
            .secure(true);

        assert!(cookie_matches_url(&c, "https://example.com/app"));
        assert!(cookie_matches_url(&c, "https://sub.example.com/app/page"));
        assert!(!cookie_matches_url(&c, "http://sub.example.com/app/page"));
        assert!(!cookie_matches_url(&c, "https://example.com/application"));
        assert!(!cookie_matches_url(&c, "https://badexample.com/app"));
    }

    #[test]
    fn ns_cookie_round_trip_preserves_http_only_secure_expires_and_same_site() {
        // Use a timestamp 1 hour in the future so macOS does not clamp it to the 400-day RFC
        // 6265bis maximum cookie lifetime.
        let future = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should be after UNIX_EPOCH")
            .as_secs() as i64
            + 3600;

        let original = WebViewCookie::new("session", "tok123", ".example.com")
            .path("/api")
            .expires(future)
            .http_only(true)
            .secure(true)
            .same_site(CookieSameSite::Strict);

        let ns = to_ns_cookie(&original).expect("NSHTTPCookie creation should succeed");
        let back = from_ns_cookie(&ns);

        assert_eq!(back.name, "session");
        assert_eq!(back.value, "tok123");
        assert_eq!(back.domain, ".example.com");
        assert_eq!(back.path, "/api");
        assert_eq!(back.expires, Some(future));
        assert!(back.http_only);
        assert!(back.secure);
        assert_eq!(back.same_site, CookieSameSite::Strict);

        let session_cookie = WebViewCookie::new("temp", "abc", "example.com")
            .same_site(CookieSameSite::None)
            .secure(true);
        let ns_session = to_ns_cookie(&session_cookie).expect("session cookie should succeed");
        let back_session = from_ns_cookie(&ns_session);
        assert_eq!(back_session.expires, None);
        assert!(!back_session.http_only);
        assert_eq!(back_session.same_site, CookieSameSite::None);
    }
}
