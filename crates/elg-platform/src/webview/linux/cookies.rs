//! Profile contexts (`WebKitWebContext` + `WebKitWebsiteDataManager`), native cookie jar
//! (`WebKitCookieManager` + `SoupCookie`), and browsing data cleanup for Linux WebKitGTK.

use super::LinuxState;
use super::ffi::{
    GError, GList, SOUP_SAME_SITE_POLICY_LAX, SOUP_SAME_SITE_POLICY_NONE,
    SOUP_SAME_SITE_POLICY_STRICT, WEBKIT_COOKIE_PERSISTENT_STORAGE_SQLITE,
    WEBKIT_WEBSITE_DATA_COOKIES, WEBKIT_WEBSITE_DATA_DISK_CACHE, WEBKIT_WEBSITE_DATA_DOM_CACHE,
    WEBKIT_WEBSITE_DATA_INDEXEDDB_DATABASES, WEBKIT_WEBSITE_DATA_LOCAL_STORAGE,
    WEBKIT_WEBSITE_DATA_MEMORY_CACHE, WEBKIT_WEBSITE_DATA_OFFLINE_APPLICATION_CACHE,
    WEBKIT_WEBSITE_DATA_SERVICE_WORKER_REGISTRATIONS, WEBKIT_WEBSITE_DATA_SESSION_STORAGE,
    WebKitGtkApi, c_str_to_string, take_gerror, to_cstring,
};
use crate::webview::{
    CookieSameSite, CookiesCallback, WebViewCookie, WebViewDataKinds, WebViewError, WebViewProfile,
    sanitize_profile_name,
};
use elg_core::{AppCode, run_app_code};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_uint, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::rc::{Rc, Weak};

/// Shared `WebKitWebContext` + `WebKitWebsiteDataManager` pair for a profile.
pub(super) struct ProfileContext {
    pub(super) web_context: *mut c_void,
    pub(super) data_manager: *mut c_void,
    pub(super) cookie_manager: *mut c_void,
    pub(super) ephemeral: bool,
}

thread_local! {
    /// Persistent profile contexts cached per profile key on the UI thread so multiple WebViews
    /// sharing `Default` or `Named(name)` share one cookie jar and storage partition.
    static PERSISTENT_PROFILES: RefCell<HashMap<String, ProfileContext>> =
        RefCell::new(HashMap::new());
}

/// Resolves or creates the `(WebKitWebContext, WebKitWebsiteDataManager, WebKitCookieManager)`
/// triplet for `profile`.
///
/// The returned handles are borrowed for persistent profiles (owned by `PERSISTENT_PROFILES`) or
/// freshly allocated for `Ephemeral` (caller drops via `release_profile`).
pub(super) fn context_for_profile(
    api: &WebKitGtkApi,
    profile: &WebViewProfile,
) -> Result<ProfileContext, WebViewError> {
    match profile {
        WebViewProfile::Ephemeral => create_ephemeral_context(api),
        WebViewProfile::Default => get_or_create_persistent(api, "default", None),
        WebViewProfile::Named(raw) => {
            let safe = sanitize_profile_name(raw)?;
            get_or_create_persistent(api, &format!("named:{safe}"), Some(&safe))
        }
    }
}

fn create_ephemeral_context(api: &WebKitGtkApi) -> Result<ProfileContext, WebViewError> {
    // SAFETY: WebKitGTK 4.1 factory calls on the main thread.
    let (data_manager, web_context, cookie_manager) = unsafe {
        let dm = (api.webkit_website_data_manager_new_ephemeral)();
        if dm.is_null() {
            return Err(WebViewError::Unavailable(
                "failed to create ephemeral WebKitWebsiteDataManager".to_owned(),
            ));
        }
        let ctx = (api.webkit_web_context_new_with_website_data_manager)(dm);
        if ctx.is_null() {
            (api.g_object_unref)(dm);
            return Err(WebViewError::Unavailable(
                "failed to create ephemeral WebKitWebContext".to_owned(),
            ));
        }
        let cm = (api.webkit_website_data_manager_get_cookie_manager)(dm);
        (dm, ctx, cm)
    };

    Ok(ProfileContext {
        web_context,
        data_manager,
        cookie_manager,
        ephemeral: true,
    })
}

fn get_or_create_persistent(
    api: &WebKitGtkApi,
    cache_key: &str,
    named: Option<&str>,
) -> Result<ProfileContext, WebViewError> {
    let existing = PERSISTENT_PROFILES.with(|map| {
        map.borrow().get(cache_key).map(|entry| ProfileContext {
            web_context: entry.web_context,
            data_manager: entry.data_manager,
            cookie_manager: entry.cookie_manager,
            ephemeral: false,
        })
    });
    if let Some(ctx) = existing {
        return Ok(ctx);
    }

    let (data_dir, cache_dir) = profile_dirs(named)?;
    ensure_private_dir(&data_dir)?;
    ensure_private_dir(&cache_dir)?;

    let c_data_dir = to_cstring(&data_dir.to_string_lossy());
    let c_cache_dir = to_cstring(&cache_dir.to_string_lossy());
    let cookie_db = data_dir.join("cookies.sqlite");
    let c_cookie_db = to_cstring(&cookie_db.to_string_lossy());

    // SAFETY: constructing persistent `WebKitWebsiteDataManager` and `WebKitWebContext` with
    // NUL-terminated property names and values, terminated by a 64-bit NULL sentinel.
    let (data_manager, web_context, cookie_manager) = unsafe {
        let dm = (api.webkit_website_data_manager_new)(
            c"base-data-directory".as_ptr(),
            c_data_dir.as_ptr(),
            c"base-cache-directory".as_ptr(),
            c_cache_dir.as_ptr(),
            ptr::null::<c_void>(),
        );
        if dm.is_null() {
            return Err(WebViewError::Platform(
                "failed to create persistent WebKitWebsiteDataManager".to_owned(),
            ));
        }
        let ctx = (api.webkit_web_context_new_with_website_data_manager)(dm);
        if ctx.is_null() {
            (api.g_object_unref)(dm);
            return Err(WebViewError::Platform(
                "failed to create persistent WebKitWebContext".to_owned(),
            ));
        }
        let cm = (api.webkit_website_data_manager_get_cookie_manager)(dm);
        if !cm.is_null() {
            (api.webkit_cookie_manager_set_persistent_storage)(
                cm,
                c_cookie_db.as_ptr(),
                WEBKIT_COOKIE_PERSISTENT_STORAGE_SQLITE,
            );
        }
        (dm, ctx, cm)
    };

    PERSISTENT_PROFILES.with(|map| {
        map.borrow_mut().insert(
            cache_key.to_owned(),
            ProfileContext {
                web_context,
                data_manager,
                cookie_manager,
                ephemeral: false,
            },
        );
    });

    Ok(ProfileContext {
        web_context,
        data_manager,
        cookie_manager,
        ephemeral: false,
    })
}

/// Releases an ephemeral profile's GObject references; persistent profiles remain cached.
pub(super) fn release_profile(api: &WebKitGtkApi, profile: &ProfileContext) {
    if !profile.ephemeral {
        return;
    }
    // SAFETY: `web_context` and `data_manager` were freshly allocated for this ephemeral profile.
    unsafe {
        if !profile.web_context.is_null() {
            (api.g_object_unref)(profile.web_context);
        }
        if !profile.data_manager.is_null() {
            (api.g_object_unref)(profile.data_manager);
        }
    }
}

fn profile_dirs(named: Option<&str>) -> Result<(PathBuf, PathBuf), WebViewError> {
    let data_base = env_path("XDG_DATA_HOME")
        .or_else(|| env_path("HOME").map(|home| home.join(".local").join("share")));
    let cache_base =
        env_path("XDG_CACHE_HOME").or_else(|| env_path("HOME").map(|home| home.join(".cache")));

    let (Some(data_base), Some(cache_base)) = (data_base, cache_base) else {
        return Err(WebViewError::Platform(
            "could not determine XDG data/cache directories (neither XDG_* nor HOME is set)"
                .to_owned(),
        ));
    };

    let sub = match named {
        Some(name) => PathBuf::from("elegance")
            .join("webview")
            .join("profiles")
            .join(name),
        None => PathBuf::from("elegance").join("webview").join("default"),
    };

    Ok((data_base.join(&sub), cache_base.join(&sub)))
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn ensure_private_dir(path: &Path) -> Result<(), WebViewError> {
    use std::os::unix::fs::DirBuilderExt;

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|e| {
            WebViewError::Platform(format!(
                "failed to create webview profile directory {}: {e}",
                path.display()
            ))
        })
}

/// Converts a LibSoup 3 `SoupCookie*` into a platform-agnostic [`WebViewCookie`].
unsafe fn from_soup_cookie(api: &WebKitGtkApi, cookie: *mut c_void) -> WebViewCookie {
    // SAFETY: `cookie` is a valid non-null `SoupCookie*`.
    unsafe {
        let name = c_str_to_string((api.soup_cookie_get_name)(cookie));
        let value = c_str_to_string((api.soup_cookie_get_value)(cookie));
        let domain = c_str_to_string((api.soup_cookie_get_domain)(cookie));
        let path = c_str_to_string((api.soup_cookie_get_path)(cookie));
        let expires_dt = (api.soup_cookie_get_expires)(cookie);
        let expires = if expires_dt.is_null() {
            None
        } else {
            Some((api.g_date_time_to_unix)(expires_dt))
        };
        let http_only = (api.soup_cookie_get_http_only)(cookie) != 0;
        let secure = (api.soup_cookie_get_secure)(cookie) != 0;
        let same_site = match (api.soup_cookie_get_same_site_policy)(cookie) {
            SOUP_SAME_SITE_POLICY_NONE => CookieSameSite::None,
            SOUP_SAME_SITE_POLICY_STRICT => CookieSameSite::Strict,
            _ => CookieSameSite::Lax,
        };

        WebViewCookie {
            name,
            value,
            domain,
            path,
            expires,
            http_only,
            secure,
            same_site,
        }
    }
}

/// Builds a newly allocated `SoupCookie*` from a [`WebViewCookie`]. Caller frees via
/// `soup_cookie_free`.
unsafe fn to_soup_cookie(api: &WebKitGtkApi, cookie: &WebViewCookie) -> *mut c_void {
    let c_name = to_cstring(&cookie.name);
    let c_value = to_cstring(&cookie.value);
    let c_domain = to_cstring(&cookie.domain);
    let c_path = to_cstring(&cookie.path);

    // SAFETY: `soup_cookie_new` copies all passed C strings and returns a newly allocated cookie.
    unsafe {
        let sc = (api.soup_cookie_new)(
            c_name.as_ptr(),
            c_value.as_ptr(),
            c_domain.as_ptr(),
            c_path.as_ptr(),
            -1,
        );
        if sc.is_null() {
            return ptr::null_mut();
        }
        if let Some(unix_secs) = cookie.expires {
            let dt = (api.g_date_time_new_from_unix_utc)(unix_secs);
            if !dt.is_null() {
                (api.soup_cookie_set_expires)(sc, dt);
                (api.g_date_time_unref)(dt);
            }
        }
        (api.soup_cookie_set_http_only)(sc, c_int_bool(cookie.http_only));
        (api.soup_cookie_set_secure)(sc, c_int_bool(cookie.secure));
        let same_site = match cookie.same_site {
            CookieSameSite::None => SOUP_SAME_SITE_POLICY_NONE,
            CookieSameSite::Lax => SOUP_SAME_SITE_POLICY_LAX,
            CookieSameSite::Strict => SOUP_SAME_SITE_POLICY_STRICT,
        };
        (api.soup_cookie_set_same_site_policy)(sc, same_site);
        sc
    }
}

fn c_int_bool(v: bool) -> std::ffi::c_int {
    i32::from(v)
}

struct GetCookiesCtx {
    api: &'static WebKitGtkApi,
    state: Weak<LinuxState>,
    on_result: CookiesCallback,
    all_cookies: bool,
}

unsafe extern "C" fn on_get_cookies_done(
    source: *mut c_void,
    res: *mut c_void,
    user_data: *mut c_void,
) {
    // SAFETY: `user_data` was allocated with `Box::into_raw` specifically for this one-shot callback.
    let ctx = unsafe { Box::from_raw(user_data.cast::<GetCookiesCtx>()) };
    let api = ctx.api;

    let mut error: *mut GError = ptr::null_mut();
    // SAFETY: finish call matches the async `webkit_cookie_manager_get_*_cookies` call.
    let list = unsafe {
        if ctx.all_cookies {
            if let Some(finish) = api.webkit_cookie_manager_get_all_cookies_finish {
                finish(source, res, &mut error)
            } else {
                ptr::null_mut()
            }
        } else {
            (api.webkit_cookie_manager_get_cookies_finish)(source, res, &mut error)
        }
    };

    if ctx.state.upgrade().is_none_or(|s| s.destroyed.get()) {
        // SAFETY: free any returned GLib resources even when detached.
        unsafe {
            if !error.is_null() {
                (api.g_error_free)(error);
            }
            if !list.is_null() {
                (api.g_list_free_full)(list, api.soup_cookie_free);
            }
        }
        run_app_code(AppCode::EventHandler, || {
            (ctx.on_result)(Err(WebViewError::Detached));
        });
        return;
    }

    if !error.is_null() {
        // SAFETY: `error` is a valid `GError` returned by WebKitGTK.
        let msg = unsafe { take_gerror(api, error) };
        if !list.is_null() {
            // SAFETY: freeing list if partially returned alongside error.
            unsafe { (api.g_list_free_full)(list, api.soup_cookie_free) };
        }
        run_app_code(AppCode::EventHandler, || {
            (ctx.on_result)(Err(WebViewError::Platform(msg)));
        });
        return;
    }

    let mut out = Vec::new();
    let mut node = list;
    while !node.is_null() {
        // SAFETY: `node` is a valid `GList` node whose `data` is a `SoupCookie*`.
        unsafe {
            if !(*node).data.is_null() {
                out.push(from_soup_cookie(api, (*node).data));
            }
            node = (*node).next;
        }
    }

    if !list.is_null() {
        // SAFETY: WebKit transfers full ownership of the `GList` and its `SoupCookie` elements.
        unsafe { (api.g_list_free_full)(list, api.soup_cookie_free) };
    }

    run_app_code(AppCode::EventHandler, || {
        (ctx.on_result)(Ok(out));
    });
}

/// Queries cookies from the profile's `WebKitCookieManager`.
pub(super) fn get_cookies(state: &Rc<LinuxState>, url: Option<&str>, on_result: CookiesCallback) {
    let api = state.api;
    if state.destroyed.get() {
        on_result(Err(WebViewError::Detached));
        return;
    }
    let cm = state.profile.cookie_manager;
    if cm.is_null() {
        on_result(Err(WebViewError::Unavailable(
            "WebKitCookieManager is unavailable".to_owned(),
        )));
        return;
    }

    if let Some(target_url) = url {
        let c_uri = to_cstring(target_url);
        let ctx = Box::into_raw(Box::new(GetCookiesCtx {
            api,
            state: Rc::downgrade(state),
            on_result,
            all_cookies: false,
        }));
        // SAFETY: calling `webkit_cookie_manager_get_cookies` on the main thread.
        unsafe {
            (api.webkit_cookie_manager_get_cookies)(
                cm,
                c_uri.as_ptr(),
                ptr::null_mut(),
                Some(on_get_cookies_done),
                ctx.cast(),
            );
        }
        return;
    }

    if let (Some(get_all), Some(_)) = (
        api.webkit_cookie_manager_get_all_cookies,
        api.webkit_cookie_manager_get_all_cookies_finish,
    ) {
        let ctx = Box::into_raw(Box::new(GetCookiesCtx {
            api,
            state: Rc::downgrade(state),
            on_result,
            all_cookies: true,
        }));
        // SAFETY: calling `webkit_cookie_manager_get_all_cookies` on the main thread.
        unsafe {
            get_all(cm, ptr::null_mut(), Some(on_get_cookies_done), ctx.cast());
        }
        return;
    }

    // Fallback for WebKitGTK < 2.42: query cookies for the webview's current URI if any.
    // SAFETY: `webkit_web_view_get_uri` returns a borrowed nullable C string on the main thread.
    let current = unsafe { c_str_to_string((api.webkit_web_view_get_uri)(state.webview)) };
    if current.is_empty() || current == "about:blank" {
        on_result(Ok(Vec::new()));
        return;
    }

    let c_uri = to_cstring(&current);
    let ctx = Box::into_raw(Box::new(GetCookiesCtx {
        api,
        state: Rc::downgrade(state),
        on_result,
        all_cookies: false,
    }));
    // SAFETY: calling `webkit_cookie_manager_get_cookies` on the main thread.
    unsafe {
        (api.webkit_cookie_manager_get_cookies)(
            cm,
            c_uri.as_ptr(),
            ptr::null_mut(),
            Some(on_get_cookies_done),
            ctx.cast(),
        );
    }
}

struct SetCookieCtx {
    api: &'static WebKitGtkApi,
    state: Weak<LinuxState>,
}

unsafe extern "C" fn on_add_cookie_done(
    source: *mut c_void,
    res: *mut c_void,
    user_data: *mut c_void,
) {
    // SAFETY: `user_data` was allocated via `Box::into_raw` for this one-shot callback.
    let ctx = unsafe { Box::from_raw(user_data.cast::<SetCookieCtx>()) };
    let mut error: *mut GError = ptr::null_mut();
    // SAFETY: finishes the matching `webkit_cookie_manager_add_cookie` call.
    unsafe {
        let _ = (ctx.api.webkit_cookie_manager_add_cookie_finish)(source, res, &mut error);
        if !error.is_null() {
            (ctx.api.g_error_free)(error);
        }
    }

    if let Some(state) = ctx.state.upgrade() {
        let rem = state.pending_pre_nav_cookies.get().saturating_sub(1);
        state.pending_pre_nav_cookies.set(rem);
        state.maybe_start_initial_source();
    }
}

/// Inserts or updates `cookie` in the profile's `WebKitCookieManager`.
pub(super) fn set_cookie(state: &Rc<LinuxState>, cookie: &WebViewCookie) {
    let api = state.api;
    if state.destroyed.get() || state.profile.cookie_manager.is_null() {
        return;
    }

    // SAFETY: creating a temporary `SoupCookie*`, passing it to `add_cookie`, then freeing it.
    let sc = unsafe { to_soup_cookie(api, cookie) };
    if sc.is_null() {
        return;
    }

    let defer_initial = state.pending_initial_source.borrow().is_some();
    if defer_initial {
        state
            .pending_pre_nav_cookies
            .set(state.pending_pre_nav_cookies.get().saturating_add(1));
        let ctx = Box::into_raw(Box::new(SetCookieCtx {
            api,
            state: Rc::downgrade(state),
        }));
        // SAFETY: `add_cookie` copies `sc` synchronously before returning.
        unsafe {
            (api.webkit_cookie_manager_add_cookie)(
                state.profile.cookie_manager,
                sc,
                ptr::null_mut(),
                Some(on_add_cookie_done),
                ctx.cast(),
            );
            (api.soup_cookie_free)(sc);
        }
    } else {
        // SAFETY: `add_cookie` copies `sc` synchronously before returning.
        unsafe {
            (api.webkit_cookie_manager_add_cookie)(
                state.profile.cookie_manager,
                sc,
                ptr::null_mut(),
                None,
                ptr::null_mut(),
            );
            (api.soup_cookie_free)(sc);
        }
    }
}

/// Deletes cookies matching `(name, domain, path)` (matching both `domain` and `.domain` variants).
pub(super) fn delete_cookie(state: &Rc<LinuxState>, name: &str, domain: &str, path: &str) {
    let api = state.api;
    if state.destroyed.get() || state.profile.cookie_manager.is_null() {
        return;
    }

    let norm_domain = domain.trim().trim_start_matches('.').to_ascii_lowercase();
    let candidates = [norm_domain.clone(), format!(".{norm_domain}")];

    for dom in &candidates {
        let target = WebViewCookie::new(name, "", dom).path(path);
        // SAFETY: building a matching `SoupCookie*`, passing to `delete_cookie`, then freeing it.
        unsafe {
            let sc = to_soup_cookie(api, &target);
            if !sc.is_null() {
                (api.webkit_cookie_manager_delete_cookie)(
                    state.profile.cookie_manager,
                    sc,
                    ptr::null_mut(),
                    None,
                    ptr::null_mut(),
                );
                (api.soup_cookie_free)(sc);
            }
        }
    }
}

/// Clears browsing data categories selected by `kinds` from the profile's `WebKitWebsiteDataManager`.
pub(super) fn clear_data(state: &Rc<LinuxState>, kinds: WebViewDataKinds) {
    let api = state.api;
    if state.destroyed.get() || kinds.is_empty() || state.profile.data_manager.is_null() {
        return;
    }

    let mut mask: c_uint = 0;
    if kinds.contains(WebViewDataKinds::COOKIES) {
        mask |= WEBKIT_WEBSITE_DATA_COOKIES;
    }
    if kinds.contains(WebViewDataKinds::CACHE) {
        mask |= WEBKIT_WEBSITE_DATA_MEMORY_CACHE
            | WEBKIT_WEBSITE_DATA_DISK_CACHE
            | WEBKIT_WEBSITE_DATA_OFFLINE_APPLICATION_CACHE
            | WEBKIT_WEBSITE_DATA_DOM_CACHE;
    }
    if kinds.contains(WebViewDataKinds::STORAGE) {
        mask |= WEBKIT_WEBSITE_DATA_SESSION_STORAGE
            | WEBKIT_WEBSITE_DATA_LOCAL_STORAGE
            | WEBKIT_WEBSITE_DATA_INDEXEDDB_DATABASES
            | WEBKIT_WEBSITE_DATA_SERVICE_WORKER_REGISTRATIONS;
    }

    if mask == 0 {
        return;
    }

    // SAFETY: `timespan = 0` clears all matching website data regardless of age.
    unsafe {
        (api.webkit_website_data_manager_clear)(
            state.profile.data_manager,
            mask,
            0,
            ptr::null_mut(),
            None,
            ptr::null_mut(),
        );
    }
}
