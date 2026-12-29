//! Embedded webview platform contract, validation helpers, and OS backends.
//!
//! All types in this module are platform-agnostic and run on the UI thread. Native OS backends
//! (Windows WebView2, macOS WKWebView, Linux WebKitGTK) and the Web `<iframe>` backend implement
//! [`WebViewBackend`] and [`WebViewInstance`].

pub mod json;
#[cfg(all(feature = "system", target_os = "linux"))]
pub(crate) mod linux;
#[cfg(all(feature = "system", target_os = "macos"))]
pub(crate) mod macos;
#[cfg(all(feature = "system", windows))]
pub(crate) mod win32;

use elg_geometry::Rect;
use std::fmt;
use std::ops::{BitOr, BitOrAssign};
use std::path::PathBuf;
use std::rc::Rc;

/// Maximum byte length accepted for a JS <-> Rust IPC message payload (4 MiB).
pub const MAX_IPC_BYTES: usize = 4 * 1024 * 1024;

/// Maximum byte length accepted for a custom protocol response body (64 MiB).
pub const MAX_CUSTOM_PROTOCOL_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

/// Maximum byte length accepted for a URL passed to a webview (64 KiB).
pub const MAX_URL_BYTES: usize = 64 * 1024;

/// Maximum byte length accepted for a named webview profile identifier.
pub const MAX_PROFILE_NAME_BYTES: usize = 128;

/// Maximum byte length accepted for a cookie name, value, domain, or path (16 KiB).
pub const MAX_COOKIE_FIELD_BYTES: usize = 16 * 1024;

/// Maximum number of custom headers accepted by `load_url_with_headers`.
pub const MAX_CUSTOM_HEADERS: usize = 64;

/// Minimum allowed zoom factor for [`WebViewInstance::set_zoom`].
pub const MIN_ZOOM_FACTOR: f64 = 0.25;

/// Maximum allowed zoom factor for [`WebViewInstance::set_zoom`].
pub const MAX_ZOOM_FACTOR: f64 = 5.0;

/// Built-in URI schemes that cannot be overridden by `.custom_protocol(...)`.
const RESERVED_SCHEMES: &[&str] = &[
    "http",
    "https",
    "file",
    "about",
    "data",
    "javascript",
    "blob",
    "ws",
    "wss",
    "mailto",
    "tel",
    "ftp",
    "chrome",
    "chrome-extension",
    "edge",
    "webkit",
    "view-source",
];

/// Identifier for a mounted webview instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WebViewId(pub u64);

/// Errors reported by webview creation, navigation, IPC, or script evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebViewError {
    /// The platform webview runtime is unavailable (for example WebView2 Runtime is not installed).
    Unavailable(String),
    /// A URL was empty, too long, or contained invalid control characters.
    InvalidUrl(String),
    /// A custom protocol scheme was malformed or reserved.
    InvalidScheme(String),
    /// A named profile identifier was empty, too long, or contained unsafe characters.
    InvalidProfile(String),
    /// A cookie field was empty, malformed, or contained forbidden characters.
    InvalidCookie(String),
    /// A custom HTTP request header name or value was invalid.
    InvalidHeader(String),
    /// An IPC or custom-protocol payload exceeded its byte limit.
    PayloadTooLarge { size: usize, limit: usize },
    /// Evaluating JavaScript failed or threw an uncaught error.
    ScriptFailed(String),
    /// Navigation failed to load the target resource.
    NavigationFailed(String),
    /// The requested operation is not supported by the active backend (for example cross-origin
    /// `eval_js` inside a browser `<iframe>`).
    Unsupported(String),
    /// The controller is not attached to a live mounted webview.
    Detached,
    /// An underlying platform error occurred.
    Platform(String),
}

impl fmt::Display for WebViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "webview runtime unavailable: {msg}"),
            Self::InvalidUrl(msg) => write!(f, "invalid webview URL: {msg}"),
            Self::InvalidScheme(msg) => write!(f, "invalid custom protocol scheme: {msg}"),
            Self::InvalidProfile(msg) => write!(f, "invalid webview profile name: {msg}"),
            Self::InvalidCookie(msg) => write!(f, "invalid webview cookie: {msg}"),
            Self::InvalidHeader(msg) => write!(f, "invalid webview header: {msg}"),
            Self::PayloadTooLarge { size, limit } => {
                write!(
                    f,
                    "webview payload ({size} bytes) exceeds limit ({limit} bytes)"
                )
            }
            Self::ScriptFailed(msg) => write!(f, "webview script failed: {msg}"),
            Self::NavigationFailed(msg) => write!(f, "webview navigation failed: {msg}"),
            Self::Unsupported(msg) => write!(f, "webview operation unsupported: {msg}"),
            Self::Detached => f.write_str("webview controller is detached"),
            Self::Platform(msg) => write!(f, "webview platform error: {msg}"),
        }
    }
}

impl std::error::Error for WebViewError {}

/// Storage and session isolation profile for a webview.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum WebViewProfile {
    /// The application's default persistent profile.
    #[default]
    Default,
    /// In-memory only: zero cookies, cache, or storage written to disk.
    Ephemeral,
    /// An isolated persistent storage partition identified by name.
    Named(String),
}

impl WebViewProfile {
    /// Convenience constructor for an isolated named persistent profile.
    pub fn named(name: impl Into<String>) -> Self {
        Self::Named(name.into())
    }
}

/// Media autoplay policy for an embedded webview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AutoplayPolicy {
    /// Media requires a user gesture before playback starts (default).
    #[default]
    UserGestureRequired,
    /// Allow autoplay with audio.
    Allow,
    /// Allow autoplay only while muted.
    AllowMuted,
    /// Disallow autoplay.
    Deny,
}

/// `SameSite` policy for a [`WebViewCookie`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CookieSameSite {
    /// Cookie is sent on cross-site requests (requires `secure = true` in modern engines).
    None,
    /// Cookie is sent on top-level cross-site navigations and same-site requests (default).
    #[default]
    Lax,
    /// Cookie is sent only on same-site requests.
    Strict,
}

/// An HTTP cookie stored in a webview profile's native cookie jar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    /// Expiration time as Unix timestamp in seconds, or `None` for a session cookie.
    pub expires: Option<i64>,
    /// Whether the cookie is hidden from `document.cookie` JavaScript access.
    pub http_only: bool,
    /// Whether the cookie is sent only over HTTPS.
    pub secure: bool,
    pub same_site: CookieSameSite,
}

impl WebViewCookie {
    /// Creates a new session cookie for `domain` with path `"/"` and `CookieSameSite::Lax`.
    pub fn new(
        name: impl Into<String>,
        value: impl Into<String>,
        domain: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            domain: domain.into(),
            path: "/".to_owned(),
            expires: None,
            http_only: false,
            secure: false,
            same_site: CookieSameSite::Lax,
        }
    }

    /// Sets the cookie path (defaults to `"/"`).
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();
        self
    }

    /// Sets the cookie expiration as a Unix timestamp in seconds (`None` makes it a session cookie).
    pub fn expires(mut self, unix_seconds: impl Into<Option<i64>>) -> Self {
        self.expires = unix_seconds.into();
        self
    }

    /// Marks the cookie as `HttpOnly`.
    pub fn http_only(mut self, http_only: bool) -> Self {
        self.http_only = http_only;
        self
    }

    /// Marks the cookie as `Secure` (HTTPS only).
    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    /// Sets the cookie's `SameSite` policy.
    pub fn same_site(mut self, same_site: impl Into<CookieSameSite>) -> Self {
        self.same_site = same_site.into();
        self
    }
}

/// Selects between `window.localStorage` and `window.sessionStorage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebStorageKind {
    /// Persistent origin-scoped `window.localStorage`.
    Local,
    /// Session-scoped `window.sessionStorage`.
    Session,
}

/// Bitmask selecting which browsing data categories [`WebViewInstance::clear_data`] removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct WebViewDataKinds(u8);

impl WebViewDataKinds {
    pub const NONE: Self = Self(0);
    pub const COOKIES: Self = Self(1 << 0);
    pub const CACHE: Self = Self(1 << 1);
    pub const STORAGE: Self = Self(1 << 2);
    pub const ALL: Self = Self(Self::COOKIES.0 | Self::CACHE.0 | Self::STORAGE.0);

    /// Whether no data kinds are selected.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether all flags in `other` are set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Raw bit representation.
    pub const fn bits(self) -> u8 {
        self.0
    }
}

impl BitOr for WebViewDataKinds {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for WebViewDataKinds {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Initial or updated content source for a webview.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WebViewSource {
    /// Navigate to a URL.
    Url(String),
    /// Render inline HTML with an optional base URL for relative links and assets.
    Html {
        html: String,
        base_url: Option<String>,
    },
    /// Mount an empty webview driven imperatively through a handle.
    #[default]
    Blank,
}

/// HTTP-like request delivered to a `.custom_protocol(scheme, handler)` callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Response returned by a `.custom_protocol(scheme, handler)` callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewResponse {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl WebViewResponse {
    /// Builds a response with explicit status code, MIME content type, and body bytes.
    pub fn new(status: u16, content_type: impl Into<String>, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: content_type.into(),
            headers: Vec::new(),
            body: body.into(),
        }
    }

    /// Builds a `200 OK` response.
    pub fn ok(content_type: impl Into<String>, body: impl Into<Vec<u8>>) -> Self {
        Self::new(200, content_type, body)
    }

    /// Builds a `200 OK` UTF-8 HTML response.
    pub fn html(html: impl Into<String>) -> Self {
        Self::ok("text/html; charset=utf-8", html.into().into_bytes())
    }

    /// Builds a `200 OK` UTF-8 plain text response.
    pub fn text(text: impl Into<String>) -> Self {
        Self::ok("text/plain; charset=utf-8", text.into().into_bytes())
    }

    /// Builds a `404 Not Found` response.
    pub fn not_found() -> Self {
        Self::new(404, "text/plain; charset=utf-8", b"Not Found".to_vec())
    }

    /// Appends a response header.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// Information about a pending navigation passed to `.on_navigate(...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavigationDecisionRequest {
    pub url: String,
    pub is_main_frame: bool,
    pub is_user_initiated: bool,
}

/// Policy decision returned by `.on_navigate(...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavigationDecision {
    /// Allow the navigation inside the webview.
    #[default]
    Allow,
    /// Block the navigation.
    Cancel,
    /// Block the navigation in the webview and open the URL in the system's default browser.
    OpenExternal,
}

/// Information about a new-window request (`window.open` / `target="_blank"`) passed to
/// `.on_new_window(...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWindowRequest {
    pub url: String,
    pub is_user_initiated: bool,
}

/// Policy decision returned by `.on_new_window(...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NewWindowDecision {
    /// Navigate the current webview to the requested URL.
    OpenInCurrent,
    /// Open the requested URL in the system's default browser.
    OpenExternal,
    /// Ignore and block the new-window request (default).
    #[default]
    Cancel,
}

/// Information about a requested file download passed to `.on_download(...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRequest {
    pub url: String,
    pub suggested_filename: String,
    pub mime_type: Option<String>,
    pub total_bytes: Option<u64>,
}

/// Policy decision returned by `.on_download(...)`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DownloadDecision {
    /// Allow the download and write it to the given destination file path.
    Allow(PathBuf),
    /// Cancel the download (default).
    #[default]
    Cancel,
}

/// Page load lifecycle event emitted to `.on_load_state(...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebViewLoadEvent {
    /// Navigation started for `url`.
    Started { url: String },
    /// Response headers received and document content has begun committing.
    Committed { url: String },
    /// Document load finished successfully.
    Finished { url: String },
    /// Navigation or document load failed.
    Failed { url: String, error: String },
}

/// Drawn geometry and visibility state synchronized from the view tree to a native webview.
///
/// Both rectangles are in logical window points. When clipped inside a `ScrollView`,
/// `visible_rect` is the clipped intersection while `drawn_frame` stays the full unclipped frame,
/// allowing backends to clip the viewport without reflowing page content.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WebViewBounds {
    pub drawn_frame: Rect,
    pub visible_rect: Rect,
    pub visible: bool,
    pub scale: f32,
}

/// Handler registered for a custom protocol scheme.
pub type CustomProtocolHandler = Rc<dyn Fn(&WebViewRequest) -> WebViewResponse>;

/// Callback invoked on the UI thread with the result of [`WebViewInstance::eval_js_result`].
pub type EvalResultCallback = Box<dyn FnOnce(Result<String, WebViewError>)>;

/// Callback invoked on the UI thread with cookies queried via [`WebViewInstance::get_cookies`].
pub type CookiesCallback = Box<dyn FnOnce(Result<Vec<WebViewCookie>, WebViewError>)>;

/// Callback invoked on the UI thread with a storage value queried via [`WebViewInstance::storage_get`].
pub type StorageGetCallback = Box<dyn FnOnce(Result<Option<String>, WebViewError>)>;

/// Callback invoked on the UI thread with storage keys queried via [`WebViewInstance::storage_keys`].
pub type StorageKeysCallback = Box<dyn FnOnce(Result<Vec<String>, WebViewError>)>;

/// Callback invoked on the UI thread with storage entries queried via
/// [`WebViewInstance::storage_entries`].
pub type StorageEntriesCallback = Box<dyn FnOnce(Result<Vec<(String, String)>, WebViewError>)>;

/// Creation-time configuration for a webview instance.
pub struct WebViewConfig {
    pub initial_source: WebViewSource,
    pub profile: WebViewProfile,
    pub user_agent: Option<String>,
    pub transparent: bool,
    pub devtools: bool,
    pub autoplay: AutoplayPolicy,
    pub context_menu: bool,
    pub init_scripts: Vec<String>,
    pub custom_protocols: Vec<(String, CustomProtocolHandler)>,
}

impl Default for WebViewConfig {
    fn default() -> Self {
        Self {
            initial_source: WebViewSource::Blank,
            profile: WebViewProfile::Default,
            user_agent: None,
            transparent: false,
            devtools: false,
            autoplay: AutoplayPolicy::UserGestureRequired,
            context_menu: true,
            init_scripts: Vec::new(),
            custom_protocols: Vec::new(),
        }
    }
}

/// UI-thread callbacks delivered from a [`WebViewInstance`] back to the view layer.
#[derive(Clone)]
pub struct WebViewCallbacks {
    pub on_url_change: Rc<dyn Fn(String)>,
    pub on_title_change: Rc<dyn Fn(String)>,
    pub on_loading_change: Rc<dyn Fn(bool)>,
    pub on_progress_change: Rc<dyn Fn(f32)>,
    pub on_history_change: Rc<dyn Fn(bool, bool)>,
    pub on_load_state: Rc<dyn Fn(WebViewLoadEvent)>,
    pub on_navigate: Rc<dyn Fn(&NavigationDecisionRequest) -> NavigationDecision>,
    pub on_new_window: Rc<dyn Fn(&NewWindowRequest) -> NewWindowDecision>,
    pub on_message: Rc<dyn Fn(&str)>,
    pub on_download: Rc<dyn Fn(&DownloadRequest) -> DownloadDecision>,
    pub on_focus_change: Rc<dyn Fn(bool)>,
    pub on_escape_key: Rc<dyn Fn()>,
}

/// A live native or browser-hosted webview instance owned by a mounted `WebView` element.
pub trait WebViewInstance {
    /// Synchronizes the native webview's logical bounds, clipping viewport, visibility, and scale.
    fn set_bounds(&self, bounds: WebViewBounds);

    /// Updates whether the webview background is transparent.
    fn set_transparent(&self, transparent: bool);

    /// Navigates to `url`.
    fn load_url(&self, url: &str);

    /// Navigates to `url` with additional HTTP request `headers`.
    fn load_url_with_headers(&self, url: &str, headers: &[(String, String)]);

    /// Loads inline `html` with an optional `base_url`.
    fn load_html(&self, html: &str, base_url: Option<&str>);

    /// Navigates backward in session history if available.
    fn go_back(&self);

    /// Navigates forward in session history if available.
    fn go_forward(&self);

    /// Reloads the current document.
    fn reload(&self);

    /// Stops an in-progress navigation or load.
    fn stop(&self);

    /// Evaluates JavaScript without returning a result.
    fn eval_js(&self, script: &str);

    /// Evaluates JavaScript and delivers the JSON-serialized result asynchronously on the UI thread.
    fn eval_js_result(&self, script: &str, on_result: EvalResultCallback);

    /// Delivers a string payload to page JavaScript (`window.elegance.onMessage`).
    fn post_message(&self, payload: &str);

    /// Sets the page zoom factor (already clamped to `[MIN_ZOOM_FACTOR, MAX_ZOOM_FACTOR]`).
    fn set_zoom(&self, factor: f64);

    /// Opens browser developer tools (no-op unless devtools were enabled at creation).
    fn open_devtools(&self);

    /// Clears the selected browsing data categories for this webview's profile.
    fn clear_data(&self, kinds: WebViewDataKinds);

    /// Queries cookies for `url` (or all cookies in the active profile when `url` is `None`).
    fn get_cookies(&self, url: Option<&str>, on_result: CookiesCallback);

    /// Inserts or updates a cookie in the active profile's native cookie jar.
    fn set_cookie(&self, cookie: &WebViewCookie);

    /// Deletes cookies matching `name`, `domain`, and `path` from the active profile's cookie jar.
    fn delete_cookie(&self, name: &str, domain: &str, path: &str);

    /// Deletes all cookies from the active profile's cookie jar.
    fn clear_cookies(&self);

    /// Reads one key from `localStorage` or `sessionStorage` in the current document's origin.
    fn storage_get(&self, kind: WebStorageKind, key: &str, on_result: StorageGetCallback);

    /// Writes one key/value pair into `localStorage` or `sessionStorage`.
    fn storage_set(&self, kind: WebStorageKind, key: &str, value: &str);

    /// Removes one key from `localStorage` or `sessionStorage`.
    fn storage_remove(&self, kind: WebStorageKind, key: &str);

    /// Lists all keys in `localStorage` or `sessionStorage` in the current document's origin.
    fn storage_keys(&self, kind: WebStorageKind, on_result: StorageKeysCallback);

    /// Lists all `(key, value)` pairs in `localStorage` or `sessionStorage`.
    fn storage_entries(&self, kind: WebStorageKind, on_result: StorageEntriesCallback);

    /// Clears all entries in `localStorage` or `sessionStorage` in the current document's origin.
    fn storage_clear(&self, kind: WebStorageKind);

    /// Gives OS/DOM keyboard focus to the webview.
    fn focus(&self);

    /// Releases OS/DOM keyboard focus from the webview.
    fn blur(&self);

    /// Deterministically destroys native resources and stops delivering callbacks.
    fn destroy(&self);
}

/// Factory bound to a parent window (or headless test harness) that creates webview instances.
pub trait WebViewBackend {
    fn create(
        &self,
        config: WebViewConfig,
        callbacks: WebViewCallbacks,
    ) -> Result<Box<dyn WebViewInstance>, WebViewError>;
}

/// A backend that always reports [`WebViewError::Unavailable`] with a clear reason.
pub struct UnavailableWebViewBackend {
    reason: String,
}

impl UnavailableWebViewBackend {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl WebViewBackend for UnavailableWebViewBackend {
    fn create(
        &self,
        _config: WebViewConfig,
        _callbacks: WebViewCallbacks,
    ) -> Result<Box<dyn WebViewInstance>, WebViewError> {
        Err(WebViewError::Unavailable(self.reason.clone()))
    }
}

/// Validates and normalizes a custom protocol scheme per RFC 3986, rejecting reserved schemes.
pub fn validate_custom_scheme(scheme: &str) -> Result<String, WebViewError> {
    let trimmed = scheme.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(WebViewError::InvalidScheme(
            "scheme must be 1..=64 ASCII characters".to_owned(),
        ));
    }

    let mut bytes = trimmed.bytes();
    let Some(first) = bytes.next() else {
        return Err(WebViewError::InvalidScheme("scheme is empty".to_owned()));
    };

    if !first.is_ascii_alphabetic() {
        return Err(WebViewError::InvalidScheme(format!(
            "scheme `{trimmed}` must start with an ASCII letter"
        )));
    }

    if !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
        return Err(WebViewError::InvalidScheme(format!(
            "scheme `{trimmed}` contains invalid characters"
        )));
    }

    let lower = trimmed.to_ascii_lowercase();
    if RESERVED_SCHEMES.contains(&lower.as_str()) {
        return Err(WebViewError::InvalidScheme(format!(
            "scheme `{lower}` is reserved"
        )));
    }

    Ok(lower)
}

/// Validates a URL string without panicking on untrusted input.
pub fn validate_url(url: &str) -> Result<&str, WebViewError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(WebViewError::InvalidUrl("URL must not be empty".to_owned()));
    }

    if trimmed.len() > MAX_URL_BYTES {
        return Err(WebViewError::InvalidUrl(format!(
            "URL length ({}) exceeds {MAX_URL_BYTES} bytes",
            trimmed.len()
        )));
    }

    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(WebViewError::InvalidUrl(
            "URL must not contain control characters".to_owned(),
        ));
    }

    Ok(trimmed)
}

/// Validates whether `url` has a safe external scheme (`http`, `https`, or `mailto`) before handing
/// it to the OS external URL launcher.
pub fn is_safe_external_url(url: &str) -> bool {
    let Ok(trimmed) = validate_url(url) else {
        return false;
    };

    let Some((scheme, _rest)) = trimmed.split_once(':') else {
        return false;
    };

    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto"
    )
}

/// Validates that an IPC message payload does not exceed [`MAX_IPC_BYTES`].
pub fn validate_ipc_payload(payload: &str) -> Result<&str, WebViewError> {
    if payload.len() > MAX_IPC_BYTES {
        return Err(WebViewError::PayloadTooLarge {
            size: payload.len(),
            limit: MAX_IPC_BYTES,
        });
    }

    Ok(payload)
}

fn has_ctl_or_semicolon(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f || b == b';')
}

/// Validates a [`WebViewCookie`] before inserting it into a native cookie jar.
pub fn validate_cookie(cookie: &WebViewCookie) -> Result<(), WebViewError> {
    if cookie.name.is_empty()
        || cookie.name.len() > MAX_COOKIE_FIELD_BYTES
        || has_ctl_or_semicolon(&cookie.name)
        || cookie.name.contains('=')
    {
        return Err(WebViewError::InvalidCookie(
            "cookie name must be non-empty and contain no control characters, ';', or '='"
                .to_owned(),
        ));
    }

    if cookie.value.len() > MAX_COOKIE_FIELD_BYTES || has_ctl_or_semicolon(&cookie.value) {
        return Err(WebViewError::InvalidCookie(
            "cookie value exceeds size limit or contains control characters or ';'".to_owned(),
        ));
    }

    if cookie.domain.is_empty()
        || cookie.domain.len() > MAX_COOKIE_FIELD_BYTES
        || has_ctl_or_semicolon(&cookie.domain)
        || cookie.domain.bytes().any(|b| b.is_ascii_whitespace())
    {
        return Err(WebViewError::InvalidCookie(
            "cookie domain must be non-empty and contain no whitespace or control characters"
                .to_owned(),
        ));
    }

    if cookie.path.is_empty()
        || !cookie.path.starts_with('/')
        || cookie.path.len() > MAX_COOKIE_FIELD_BYTES
        || has_ctl_or_semicolon(&cookie.path)
    {
        return Err(WebViewError::InvalidCookie(
            "cookie path must start with '/' and contain no control characters or ';'".to_owned(),
        ));
    }

    Ok(())
}

/// Validates `(name, domain, path)` for [`WebViewInstance::delete_cookie`].
pub fn validate_cookie_delete(name: &str, domain: &str, path: &str) -> Result<(), WebViewError> {
    if name.is_empty() || domain.is_empty() || path.is_empty() || !path.starts_with('/') {
        return Err(WebViewError::InvalidCookie(
            "delete_cookie requires non-empty name, domain, and path starting with '/'".to_owned(),
        ));
    }
    if has_ctl_or_semicolon(name) || has_ctl_or_semicolon(domain) || has_ctl_or_semicolon(path) {
        return Err(WebViewError::InvalidCookie(
            "delete_cookie fields must not contain control characters or ';'".to_owned(),
        ));
    }
    Ok(())
}

/// Validates custom HTTP headers passed to `load_url_with_headers`.
pub fn validate_headers(headers: &[(String, String)]) -> Result<(), WebViewError> {
    if headers.len() > MAX_CUSTOM_HEADERS {
        return Err(WebViewError::InvalidHeader(format!(
            "header count ({}) exceeds limit ({MAX_CUSTOM_HEADERS})",
            headers.len()
        )));
    }
    for (name, value) in headers {
        if name.is_empty()
            || name.len() > 1024
            || name.bytes().any(|b| b <= 0x20 || b == 0x7f || b == b':')
        {
            return Err(WebViewError::InvalidHeader(format!(
                "invalid HTTP header name `{name}`"
            )));
        }
        if value.len() > MAX_COOKIE_FIELD_BYTES
            || value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
        {
            return Err(WebViewError::InvalidHeader(format!(
                "invalid HTTP header value for `{name}`"
            )));
        }
    }
    Ok(())
}

/// Validates a `localStorage` or `sessionStorage` key or value against [`MAX_IPC_BYTES`].
pub fn validate_storage_str(value: &str) -> Result<&str, WebViewError> {
    validate_ipc_payload(value)
}

/// Validates and sanitizes a [`WebViewProfile::Named`] identifier so it cannot escape storage
/// directories via path traversal or invalid filesystem characters.
pub fn sanitize_profile_name(name: &str) -> Result<String, WebViewError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PROFILE_NAME_BYTES {
        return Err(WebViewError::InvalidProfile(format!(
            "profile name must be 1..={MAX_PROFILE_NAME_BYTES} characters"
        )));
    }

    if trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(WebViewError::InvalidProfile(format!(
            "profile name `{trimmed}` may only contain ASCII letters, digits, '-', '_', and '.'"
        )));
    }

    Ok(trimmed.to_owned())
}

/// Clamps a zoom factor to a safe finite range (`[MIN_ZOOM_FACTOR, MAX_ZOOM_FACTOR]`).
pub fn clamp_zoom(factor: f64) -> f64 {
    if !factor.is_finite() || factor <= 0.0 {
        return 1.0;
    }

    factor.clamp(MIN_ZOOM_FACTOR, MAX_ZOOM_FACTOR)
}

/// Clamps load progress to `[0.0, 1.0]`, replacing non-finite values with `0.0`.
pub fn clamp_progress(progress: f32) -> f32 {
    if !progress.is_finite() {
        return 0.0;
    }

    progress.clamp(0.0, 1.0)
}

/// Escapes `value` for safe inclusion inside an HTML attribute value quoted with `"`.
pub fn escape_html_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// JavaScript bridge injected into webviews so page scripts can communicate with Rust via
/// `window.elegance.postMessage(payload)` and `window.elegance.onMessage(callback)`.
pub const WEBVIEW2_IPC_BRIDGE_SCRIPT: &str = r#"(function() {
  if (window.elegance && window.elegance.__installed) { return; }
  const listeners = [];
  window.elegance = {
    __installed: true,
    postMessage: function(payload) {
      const text = typeof payload === 'string' ? payload : JSON.stringify(payload);
      if (window.chrome && window.chrome.webview) {
        window.chrome.webview.postMessage(text);
      }
    },
    onMessage: function(callback) {
      if (typeof callback === 'function') {
        listeners.push(callback);
      }
    }
  };
  if (window.chrome && window.chrome.webview) {
    window.chrome.webview.addEventListener('message', function(event) {
      for (let i = 0; i < listeners.length; i++) {
        try { listeners[i](event.data); } catch (_) {}
      }
    });
  }
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_scheme_validation_accepts_valid_and_rejects_reserved_or_malformed() {
        assert_eq!(validate_custom_scheme("app").unwrap(), "app");
        assert_eq!(validate_custom_scheme("My-App+1.0").unwrap(), "my-app+1.0");

        assert!(matches!(
            validate_custom_scheme(""),
            Err(WebViewError::InvalidScheme(_))
        ));
        assert!(matches!(
            validate_custom_scheme("1app"),
            Err(WebViewError::InvalidScheme(_))
        ));
        assert!(matches!(
            validate_custom_scheme("bad_scheme"),
            Err(WebViewError::InvalidScheme(_))
        ));
        assert!(matches!(
            validate_custom_scheme("https"),
            Err(WebViewError::InvalidScheme(_))
        ));
        assert!(matches!(
            validate_custom_scheme("JAVASCRIPT"),
            Err(WebViewError::InvalidScheme(_))
        ));
        assert!(matches!(
            validate_custom_scheme("file"),
            Err(WebViewError::InvalidScheme(_))
        ));
    }

    #[test]
    fn url_validation_enforces_bounds_and_control_char_checks() {
        assert_eq!(
            validate_url("  https://example.com/a?b=1  ").unwrap(),
            "https://example.com/a?b=1"
        );
        assert!(validate_url("").is_err());
        assert!(validate_url("   ").is_err());
        assert!(validate_url("https://example.com/\0bad").is_err());
        assert!(validate_url("https://example.com/\nline").is_err());
        assert!(validate_url(&"a".repeat(MAX_URL_BYTES + 1)).is_err());

        assert!(is_safe_external_url("https://eleganceui.github.io/"));
        assert!(is_safe_external_url("http://localhost:8080"));
        assert!(is_safe_external_url("mailto:hi@example.com"));
        assert!(!is_safe_external_url("file:///etc/passwd"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(!is_safe_external_url("app://local/index.html"));
    }

    #[test]
    fn profile_name_sanitization_blocks_path_traversal() {
        assert_eq!(sanitize_profile_name("workspace-1").unwrap(), "workspace-1");
        assert_eq!(sanitize_profile_name("user_a.dev").unwrap(), "user_a.dev");
        assert!(sanitize_profile_name("").is_err());
        assert!(sanitize_profile_name("..").is_err());
        assert!(sanitize_profile_name("a/../b").is_err());
        assert!(sanitize_profile_name("a/b").is_err());
        assert!(sanitize_profile_name("a\\b").is_err());
        assert!(sanitize_profile_name("has space").is_err());
    }

    #[test]
    fn ipc_payload_size_limit_and_data_kinds_bitmask_work() {
        assert!(validate_ipc_payload("hello").is_ok());
        let oversized = "x".repeat(MAX_IPC_BYTES + 1);
        assert!(matches!(
            validate_ipc_payload(&oversized),
            Err(WebViewError::PayloadTooLarge { .. })
        ));

        let kinds = WebViewDataKinds::COOKIES | WebViewDataKinds::CACHE;
        assert!(kinds.contains(WebViewDataKinds::COOKIES));
        assert!(kinds.contains(WebViewDataKinds::CACHE));
        assert!(!kinds.contains(WebViewDataKinds::STORAGE));
        assert!(WebViewDataKinds::ALL.contains(kinds));
        assert!(WebViewDataKinds::NONE.is_empty());
    }

    #[test]
    fn zoom_and_progress_clamping_handles_non_finite_values() {
        assert_eq!(clamp_zoom(f64::NAN), 1.0);
        assert_eq!(clamp_zoom(-2.0), 1.0);
        assert_eq!(clamp_zoom(0.1), MIN_ZOOM_FACTOR);
        assert_eq!(clamp_zoom(10.0), MAX_ZOOM_FACTOR);
        assert_eq!(clamp_zoom(1.5), 1.5);

        assert_eq!(clamp_progress(f32::NAN), 0.0);
        assert_eq!(clamp_progress(-0.5), 0.0);
        assert_eq!(clamp_progress(1.5), 1.0);
        assert_eq!(clamp_progress(0.42), 0.42);
    }

    #[test]
    fn cookie_and_header_validation_rejects_injection_and_malformed_inputs() {
        let valid = WebViewCookie::new("sid", "abc123", ".example.com")
            .path("/")
            .http_only(true)
            .secure(true);
        assert!(validate_cookie(&valid).is_ok());

        assert!(validate_cookie(&WebViewCookie::new("", "v", "example.com")).is_err());
        assert!(validate_cookie(&WebViewCookie::new("a=b", "v", "example.com")).is_err());
        assert!(validate_cookie(&WebViewCookie::new("a", "v; Secure", "example.com")).is_err());
        assert!(validate_cookie(&WebViewCookie::new("a", "v", "bad domain")).is_err());
        assert!(
            validate_cookie(&WebViewCookie::new("a", "v", "example.com").path("no-slash")).is_err()
        );

        assert!(validate_cookie_delete("sid", "example.com", "/").is_ok());
        assert!(validate_cookie_delete("", "example.com", "/").is_err());
        assert!(validate_cookie_delete("sid", "example.com", "bad").is_err());

        assert!(validate_headers(&[("Authorization".into(), "Bearer tok".into())]).is_ok());
        assert!(validate_headers(&[("Bad:Name".into(), "v".into())]).is_err());
        assert!(validate_headers(&[("X-Test".into(), "a\r\nb".into())]).is_err());
    }
}
