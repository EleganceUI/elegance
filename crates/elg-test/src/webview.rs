//! Headless in-memory [`WebViewBackend`] test double ([`FakeWebViewHost`] and [`FakeWebView`]).

use elg_platform::webview::{
    AutoplayPolicy, CookiesCallback, CustomProtocolHandler, DownloadDecision, DownloadRequest,
    EvalResultCallback, NavigationDecision, NavigationDecisionRequest, NewWindowDecision,
    NewWindowRequest, StorageEntriesCallback, StorageGetCallback, StorageKeysCallback,
    WebStorageKind, WebViewBackend, WebViewBounds, WebViewCallbacks, WebViewConfig, WebViewCookie,
    WebViewDataKinds, WebViewError, WebViewInstance, WebViewLoadEvent, WebViewProfile,
    WebViewRequest, WebViewResponse, WebViewSource,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Imperative session history action recorded by [`FakeWebView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeHistoryAction {
    GoBack,
    GoForward,
    Reload,
    Stop,
}

type EvalHandler = Box<dyn FnMut(&str) -> Result<String, WebViewError>>;
type RecordedHeaderRequest = (String, Vec<(String, String)>);

struct FakeWebViewState {
    profile: WebViewProfile,
    user_agent: Option<String>,
    devtools: bool,
    autoplay: AutoplayPolicy,
    context_menu: bool,
    init_scripts: Vec<String>,
    custom_protocols: Vec<(String, CustomProtocolHandler)>,
    callbacks: WebViewCallbacks,
    loaded_urls: RefCell<Vec<String>>,
    loaded_urls_with_headers: RefCell<Vec<RecordedHeaderRequest>>,
    loaded_html: RefCell<Vec<(String, Option<String>)>>,
    eval_scripts: RefCell<Vec<String>>,
    posted_messages: RefCell<Vec<String>>,
    history_actions: RefCell<Vec<FakeHistoryAction>>,
    cleared_data: RefCell<Vec<WebViewDataKinds>>,
    cookies: RefCell<Vec<WebViewCookie>>,
    local_storage: RefCell<BTreeMap<String, String>>,
    session_storage: RefCell<BTreeMap<String, String>>,
    bounds: Cell<Option<WebViewBounds>>,
    transparent: Cell<bool>,
    zoom: Cell<f64>,
    devtools_opened: Cell<usize>,
    focused: Cell<bool>,
    destroyed: Cell<bool>,
    eval_handler: RefCell<Option<EvalHandler>>,
}

/// Inspectable and controllable handle to a headless webview instance created by
/// [`FakeWebViewHost`].
#[derive(Clone)]
pub struct FakeWebView {
    state: Rc<FakeWebViewState>,
}

impl FakeWebView {
    /// Storage profile passed at creation.
    pub fn profile(&self) -> &WebViewProfile {
        &self.state.profile
    }

    /// Custom `User-Agent` passed at creation, if any.
    pub fn user_agent(&self) -> Option<&str> {
        self.state.user_agent.as_deref()
    }

    /// Whether developer tools were enabled at creation.
    pub fn devtools_enabled(&self) -> bool {
        self.state.devtools
    }

    /// Autoplay policy configured at creation.
    pub fn autoplay(&self) -> AutoplayPolicy {
        self.state.autoplay
    }

    /// Whether the native context menu was enabled at creation.
    pub fn context_menu_enabled(&self) -> bool {
        self.state.context_menu
    }

    /// Document-start init scripts registered at creation.
    pub fn init_scripts(&self) -> &[String] {
        &self.state.init_scripts
    }

    /// Normalized custom protocol schemes registered at creation.
    pub fn custom_protocol_schemes(&self) -> Vec<String> {
        self.state
            .custom_protocols
            .iter()
            .map(|(scheme, _)| scheme.clone())
            .collect()
    }

    /// Every URL passed to `load_url` (including initial `WebViewSource::Url`).
    pub fn loaded_urls(&self) -> Vec<String> {
        self.state.loaded_urls.borrow().clone()
    }

    /// Every `(url, headers)` request passed to `load_url_with_headers`.
    pub fn loaded_urls_with_headers(&self) -> Vec<RecordedHeaderRequest> {
        self.state.loaded_urls_with_headers.borrow().clone()
    }

    /// Snapshot of all cookies currently stored in this fake webview's cookie jar.
    pub fn cookies_snapshot(&self) -> Vec<WebViewCookie> {
        self.state.cookies.borrow().clone()
    }

    /// Snapshot of all entries in `localStorage`.
    pub fn local_storage_snapshot(&self) -> BTreeMap<String, String> {
        self.state.local_storage.borrow().clone()
    }

    /// Snapshot of all entries in `sessionStorage`.
    pub fn session_storage_snapshot(&self) -> BTreeMap<String, String> {
        self.state.session_storage.borrow().clone()
    }

    /// Seeds a cookie directly into the fake cookie jar (for testing reads).
    pub fn seed_cookie(&self, cookie: WebViewCookie) {
        upsert_cookie(&mut self.state.cookies.borrow_mut(), cookie);
    }

    /// Seeds a storage entry directly into the fake storage map (for testing reads).
    pub fn seed_storage(
        &self,
        kind: WebStorageKind,
        key: impl Into<String>,
        value: impl Into<String>,
    ) {
        match kind {
            WebStorageKind::Local => {
                self.state
                    .local_storage
                    .borrow_mut()
                    .insert(key.into(), value.into());
            }
            WebStorageKind::Session => {
                self.state
                    .session_storage
                    .borrow_mut()
                    .insert(key.into(), value.into());
            }
        }
    }

    /// The most recently loaded URL, if any.
    pub fn last_url(&self) -> Option<String> {
        self.state.loaded_urls.borrow().last().cloned()
    }

    /// Every `(html, base_url)` pair passed to `load_html` (including initial HTML).
    pub fn loaded_html(&self) -> Vec<(String, Option<String>)> {
        self.state.loaded_html.borrow().clone()
    }

    /// The most recently loaded `(html, base_url)`, if any.
    pub fn last_html(&self) -> Option<(String, Option<String>)> {
        self.state.loaded_html.borrow().last().cloned()
    }

    /// Every JavaScript snippet passed to `eval_js` or `eval_js_result`.
    pub fn eval_scripts(&self) -> Vec<String> {
        self.state.eval_scripts.borrow().clone()
    }

    /// Every string payload passed to `post_message` (Rust -> JS).
    pub fn posted_messages(&self) -> Vec<String> {
        self.state.posted_messages.borrow().clone()
    }

    /// Recorded `go_back`, `go_forward`, `reload`, and `stop` calls.
    pub fn history_actions(&self) -> Vec<FakeHistoryAction> {
        self.state.history_actions.borrow().clone()
    }

    /// Recorded `clear_data` calls.
    pub fn cleared_data(&self) -> Vec<WebViewDataKinds> {
        self.state.cleared_data.borrow().clone()
    }

    /// Most recent synchronized drawn/clipped bounds and visibility state.
    pub fn bounds(&self) -> Option<WebViewBounds> {
        self.state.bounds.get()
    }

    /// Current transparency flag.
    pub fn is_transparent(&self) -> bool {
        self.state.transparent.get()
    }

    /// Current zoom factor.
    pub fn zoom(&self) -> f64 {
        self.state.zoom.get()
    }

    /// Number of times `open_devtools` reached the backend.
    pub fn devtools_opened_count(&self) -> usize {
        self.state.devtools_opened.get()
    }

    /// Whether the webview currently holds native focus.
    pub fn is_focused(&self) -> bool {
        self.state.focused.get()
    }

    /// Whether `destroy()` has been called (for example on view unmount).
    pub fn is_destroyed(&self) -> bool {
        self.state.destroyed.get()
    }

    /// Configures a deterministic handler for `eval_js_result` calls.
    pub fn set_eval_handler(
        &self,
        handler: impl FnMut(&str) -> Result<String, WebViewError> + 'static,
    ) {
        *self.state.eval_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Simulates a navigation policy check and returns the app's [`NavigationDecision`].
    pub fn simulate_navigate(
        &self,
        url: impl Into<String>,
        is_main_frame: bool,
        is_user_initiated: bool,
    ) -> NavigationDecision {
        let req = NavigationDecisionRequest {
            url: url.into(),
            is_main_frame,
            is_user_initiated,
        };
        (self.state.callbacks.on_navigate)(&req)
    }

    /// Simulates a `window.open` / `target="_blank"` request and returns the app's decision.
    pub fn simulate_new_window(
        &self,
        url: impl Into<String>,
        is_user_initiated: bool,
    ) -> NewWindowDecision {
        let req = NewWindowRequest {
            url: url.into(),
            is_user_initiated,
        };
        (self.state.callbacks.on_new_window)(&req)
    }

    /// Simulates a JS -> Rust `window.elegance.postMessage(payload)` call.
    pub fn simulate_message(&self, payload: &str) {
        (self.state.callbacks.on_message)(payload);
    }

    /// Simulates a document title change.
    pub fn simulate_title(&self, title: impl Into<String>) {
        (self.state.callbacks.on_title_change)(title.into());
    }

    /// Simulates a URL update from inside the webview.
    pub fn simulate_url(&self, url: impl Into<String>) {
        (self.state.callbacks.on_url_change)(url.into());
    }

    /// Simulates a loading-state boolean update.
    pub fn simulate_loading(&self, loading: bool) {
        (self.state.callbacks.on_loading_change)(loading);
    }

    /// Simulates a load-progress update (`0.0..=1.0`).
    pub fn simulate_progress(&self, progress: f32) {
        (self.state.callbacks.on_progress_change)(progress);
    }

    /// Simulates a session history availability update.
    pub fn simulate_history(&self, can_go_back: bool, can_go_forward: bool) {
        (self.state.callbacks.on_history_change)(can_go_back, can_go_forward);
    }

    /// Simulates a [`WebViewLoadEvent`] (and mirrors loading/progress/url state onto the handle).
    pub fn simulate_load_event(&self, event: WebViewLoadEvent) {
        match &event {
            WebViewLoadEvent::Started { url } => {
                (self.state.callbacks.on_url_change)(url.clone());
                (self.state.callbacks.on_loading_change)(true);
                (self.state.callbacks.on_progress_change)(0.1);
            }
            WebViewLoadEvent::Committed { url } => {
                (self.state.callbacks.on_url_change)(url.clone());
                (self.state.callbacks.on_progress_change)(0.5);
            }
            WebViewLoadEvent::Finished { url } => {
                (self.state.callbacks.on_url_change)(url.clone());
                (self.state.callbacks.on_loading_change)(false);
                (self.state.callbacks.on_progress_change)(1.0);
            }
            WebViewLoadEvent::Failed { .. } => {
                (self.state.callbacks.on_loading_change)(false);
                (self.state.callbacks.on_progress_change)(0.0);
            }
        }
        (self.state.callbacks.on_load_state)(event);
    }

    /// Simulates a download request and returns the app's [`DownloadDecision`].
    pub fn simulate_download(&self, request: DownloadRequest) -> DownloadDecision {
        (self.state.callbacks.on_download)(&request)
    }

    /// Dispatches a custom protocol request to the registered handler for `scheme`, if any.
    pub fn simulate_custom_protocol(
        &self,
        scheme: &str,
        request: WebViewRequest,
    ) -> Option<WebViewResponse> {
        let lower = scheme.to_ascii_lowercase();
        self.state
            .custom_protocols
            .iter()
            .find(|(s, _)| s == &lower)
            .map(|(_, handler)| handler(&request))
    }

    /// Simulates the user clicking inside (true) or outside (false) the native webview.
    pub fn simulate_focus(&self, focused: bool) {
        self.state.focused.set(focused);
        (self.state.callbacks.on_focus_change)(focused);
    }

    /// Simulates pressing Escape while focus is inside the native webview.
    pub fn simulate_escape(&self) {
        (self.state.callbacks.on_escape_key)();
    }
}

struct FakeWebViewInstance {
    state: Rc<FakeWebViewState>,
}

impl WebViewInstance for FakeWebViewInstance {
    fn set_bounds(&self, bounds: WebViewBounds) {
        self.state.bounds.set(Some(bounds));
    }

    fn set_transparent(&self, transparent: bool) {
        self.state.transparent.set(transparent);
    }

    fn load_url(&self, url: &str) {
        self.state.loaded_urls.borrow_mut().push(url.to_owned());
    }

    fn load_url_with_headers(&self, url: &str, headers: &[(String, String)]) {
        self.state.loaded_urls.borrow_mut().push(url.to_owned());
        self.state
            .loaded_urls_with_headers
            .borrow_mut()
            .push((url.to_owned(), headers.to_vec()));
    }

    fn load_html(&self, html: &str, base_url: Option<&str>) {
        self.state
            .loaded_html
            .borrow_mut()
            .push((html.to_owned(), base_url.map(str::to_owned)));
    }

    fn go_back(&self) {
        self.state
            .history_actions
            .borrow_mut()
            .push(FakeHistoryAction::GoBack);
    }

    fn go_forward(&self) {
        self.state
            .history_actions
            .borrow_mut()
            .push(FakeHistoryAction::GoForward);
    }

    fn reload(&self) {
        self.state
            .history_actions
            .borrow_mut()
            .push(FakeHistoryAction::Reload);
    }

    fn stop(&self) {
        self.state
            .history_actions
            .borrow_mut()
            .push(FakeHistoryAction::Stop);
    }

    fn eval_js(&self, script: &str) {
        self.state.eval_scripts.borrow_mut().push(script.to_owned());
    }

    fn eval_js_result(&self, script: &str, on_result: EvalResultCallback) {
        self.state.eval_scripts.borrow_mut().push(script.to_owned());
        let result = match self.state.eval_handler.borrow_mut().as_mut() {
            Some(handler) => handler(script),
            None => Ok("null".to_owned()),
        };
        on_result(result);
    }

    fn post_message(&self, payload: &str) {
        self.state
            .posted_messages
            .borrow_mut()
            .push(payload.to_owned());
    }

    fn set_zoom(&self, factor: f64) {
        self.state.zoom.set(factor);
    }

    fn open_devtools(&self) {
        self.state
            .devtools_opened
            .set(self.state.devtools_opened.get() + 1);
    }

    fn clear_data(&self, kinds: WebViewDataKinds) {
        self.state.cleared_data.borrow_mut().push(kinds);
        if kinds.contains(WebViewDataKinds::COOKIES) {
            self.state.cookies.borrow_mut().clear();
        }
        if kinds.contains(WebViewDataKinds::STORAGE) {
            self.state.local_storage.borrow_mut().clear();
            self.state.session_storage.borrow_mut().clear();
        }
    }

    fn get_cookies(&self, url: Option<&str>, on_result: CookiesCallback) {
        let cookies = self.state.cookies.borrow();
        let filtered: Vec<WebViewCookie> = match url {
            Some(target) => cookies
                .iter()
                .filter(|c| cookie_matches_url(c, target))
                .cloned()
                .collect(),
            None => cookies.clone(),
        };
        drop(cookies);
        on_result(Ok(filtered));
    }

    fn set_cookie(&self, cookie: &WebViewCookie) {
        upsert_cookie(&mut self.state.cookies.borrow_mut(), cookie.clone());
    }

    fn delete_cookie(&self, name: &str, domain: &str, path: &str) {
        let domain_norm = domain.trim_start_matches('.').to_ascii_lowercase();
        self.state.cookies.borrow_mut().retain(|c| {
            !(c.name == name
                && c.domain.trim_start_matches('.').to_ascii_lowercase() == domain_norm
                && c.path == path)
        });
    }

    fn clear_cookies(&self) {
        self.state.cookies.borrow_mut().clear();
    }

    fn storage_get(&self, kind: WebStorageKind, key: &str, on_result: StorageGetCallback) {
        let value = match kind {
            WebStorageKind::Local => self.state.local_storage.borrow().get(key).cloned(),
            WebStorageKind::Session => self.state.session_storage.borrow().get(key).cloned(),
        };
        on_result(Ok(value));
    }

    fn storage_set(&self, kind: WebStorageKind, key: &str, value: &str) {
        match kind {
            WebStorageKind::Local => {
                self.state
                    .local_storage
                    .borrow_mut()
                    .insert(key.to_owned(), value.to_owned());
            }
            WebStorageKind::Session => {
                self.state
                    .session_storage
                    .borrow_mut()
                    .insert(key.to_owned(), value.to_owned());
            }
        }
    }

    fn storage_remove(&self, kind: WebStorageKind, key: &str) {
        match kind {
            WebStorageKind::Local => {
                self.state.local_storage.borrow_mut().remove(key);
            }
            WebStorageKind::Session => {
                self.state.session_storage.borrow_mut().remove(key);
            }
        }
    }

    fn storage_keys(&self, kind: WebStorageKind, on_result: StorageKeysCallback) {
        let keys = match kind {
            WebStorageKind::Local => self.state.local_storage.borrow().keys().cloned().collect(),
            WebStorageKind::Session => self
                .state
                .session_storage
                .borrow()
                .keys()
                .cloned()
                .collect(),
        };
        on_result(Ok(keys));
    }

    fn storage_entries(&self, kind: WebStorageKind, on_result: StorageEntriesCallback) {
        let entries = match kind {
            WebStorageKind::Local => self
                .state
                .local_storage
                .borrow()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            WebStorageKind::Session => self
                .state
                .session_storage
                .borrow()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        on_result(Ok(entries));
    }

    fn storage_clear(&self, kind: WebStorageKind) {
        match kind {
            WebStorageKind::Local => self.state.local_storage.borrow_mut().clear(),
            WebStorageKind::Session => self.state.session_storage.borrow_mut().clear(),
        }
    }

    fn focus(&self) {
        self.state.focused.set(true);
    }

    fn blur(&self) {
        self.state.focused.set(false);
    }

    fn destroy(&self) {
        self.state.destroyed.set(true);
    }
}

impl Drop for FakeWebViewInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}

/// In-memory [`WebViewBackend`] installed by [`TestWindow`](crate::TestWindow) to capture and drive
/// mounted `WebView` instances without any OS browser runtime.
#[derive(Default)]
pub struct FakeWebViewHost {
    created: RefCell<Vec<FakeWebView>>,
    fail_create: RefCell<Option<WebViewError>>,
}

impl FakeWebViewHost {
    /// Creates an empty headless webview host.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configures subsequent `create` calls to fail with `error` (useful for testing missing
    /// runtime error handling).
    pub fn fail_next_with(&self, error: Option<WebViewError>) {
        *self.fail_create.borrow_mut() = error;
    }

    /// All webview instances created on this host, in mount order.
    pub fn all(&self) -> Vec<FakeWebView> {
        self.created.borrow().clone()
    }

    /// The most recently created webview instance, if any.
    pub fn latest(&self) -> Option<FakeWebView> {
        self.created.borrow().last().cloned()
    }

    /// All webview instances that have not yet been destroyed.
    pub fn live(&self) -> Vec<FakeWebView> {
        self.created
            .borrow()
            .iter()
            .filter(|w| !w.is_destroyed())
            .cloned()
            .collect()
    }
}

impl WebViewBackend for FakeWebViewHost {
    fn create(
        &self,
        config: WebViewConfig,
        callbacks: WebViewCallbacks,
    ) -> Result<Box<dyn WebViewInstance>, WebViewError> {
        if let Some(err) = self.fail_create.borrow().clone() {
            return Err(err);
        }

        let loaded_urls = match &config.initial_source {
            WebViewSource::Url(url) => vec![url.clone()],
            _ => Vec::new(),
        };
        let loaded_html = match &config.initial_source {
            WebViewSource::Html { html, base_url } => vec![(html.clone(), base_url.clone())],
            _ => Vec::new(),
        };

        let state = Rc::new(FakeWebViewState {
            profile: config.profile,
            user_agent: config.user_agent,
            devtools: config.devtools,
            autoplay: config.autoplay,
            context_menu: config.context_menu,
            init_scripts: config.init_scripts,
            custom_protocols: config.custom_protocols,
            callbacks,
            loaded_urls: RefCell::new(loaded_urls),
            loaded_urls_with_headers: RefCell::new(Vec::new()),
            loaded_html: RefCell::new(loaded_html),
            eval_scripts: RefCell::new(Vec::new()),
            posted_messages: RefCell::new(Vec::new()),
            history_actions: RefCell::new(Vec::new()),
            cleared_data: RefCell::new(Vec::new()),
            cookies: RefCell::new(Vec::new()),
            local_storage: RefCell::new(BTreeMap::new()),
            session_storage: RefCell::new(BTreeMap::new()),
            bounds: Cell::new(None),
            transparent: Cell::new(config.transparent),
            zoom: Cell::new(1.0),
            devtools_opened: Cell::new(0),
            focused: Cell::new(false),
            destroyed: Cell::new(false),
            eval_handler: RefCell::new(None),
        });

        self.created.borrow_mut().push(FakeWebView {
            state: state.clone(),
        });

        Ok(Box::new(FakeWebViewInstance { state }))
    }
}

fn upsert_cookie(jar: &mut Vec<WebViewCookie>, cookie: WebViewCookie) {
    let norm = cookie.domain.trim_start_matches('.').to_ascii_lowercase();
    if let Some(existing) = jar.iter_mut().find(|c| {
        c.name == cookie.name
            && c.domain.trim_start_matches('.').to_ascii_lowercase() == norm
            && c.path == cookie.path
    }) {
        *existing = cookie;
    } else {
        jar.push(cookie);
    }
}

fn cookie_matches_url(cookie: &WebViewCookie, url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    if cookie.secure && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let host = authority
        .split('@')
        .next_back()
        .unwrap_or(authority)
        .split(':')
        .next()
        .unwrap_or(authority)
        .to_ascii_lowercase();
    let cookie_domain = cookie.domain.trim_start_matches('.').to_ascii_lowercase();
    let domain_ok = host == cookie_domain
        || (host.len() > cookie_domain.len()
            && host.ends_with(&cookie_domain)
            && host.as_bytes()[host.len() - cookie_domain.len() - 1] == b'.');
    if !domain_ok {
        return false;
    }
    let path_only = path_part.split(['?', '#']).next().unwrap_or("/");
    path_only == cookie.path
        || (cookie.path.ends_with('/') && path_only.starts_with(&cookie.path))
        || (path_only.starts_with(&cookie.path)
            && path_only.as_bytes().get(cookie.path.len()) == Some(&b'/'))
}
