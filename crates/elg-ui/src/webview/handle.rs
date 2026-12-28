//! Reactive and imperative controller for a mounted [`WebView`](super::WebView).

use elg_core::{AppCode, run_app_code};
use elg_platform::webview::{
    CookiesCallback, EvalResultCallback, StorageEntriesCallback, StorageGetCallback,
    StorageKeysCallback, WebStorageKind, WebViewCookie, WebViewDataKinds, WebViewError,
    WebViewInstance, clamp_progress, clamp_zoom, validate_cookie, validate_cookie_delete,
    validate_headers, validate_ipc_payload, validate_storage_str, validate_url,
};
use elg_reactive::{Signal, State, untrack, without_scope};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

/// Maximum number of imperative commands queued before a handle is attached to a mounted webview.
const MAX_PENDING_COMMANDS: usize = 64;

enum PendingCommand {
    LoadUrl(String),
    LoadUrlWithHeaders {
        url: String,
        headers: Vec<(String, String)>,
    },
    LoadHtml {
        html: String,
        base_url: Option<String>,
    },
    GoBack,
    GoForward,
    Reload,
    Stop,
    EvalJs(String),
    EvalJsResult {
        script: String,
        on_result: EvalResultCallback,
    },
    PostMessage(String),
    SetZoom(f64),
    OpenDevtools,
    ClearData(WebViewDataKinds),
    GetCookies {
        url: Option<String>,
        on_result: CookiesCallback,
    },
    SetCookie(WebViewCookie),
    DeleteCookie {
        name: String,
        domain: String,
        path: String,
    },
    ClearCookies,
    StorageGet {
        kind: WebStorageKind,
        key: String,
        on_result: StorageGetCallback,
    },
    StorageSet {
        kind: WebStorageKind,
        key: String,
        value: String,
    },
    StorageRemove {
        kind: WebStorageKind,
        key: String,
    },
    StorageKeys {
        kind: WebStorageKind,
        on_result: StorageKeysCallback,
    },
    StorageEntries {
        kind: WebStorageKind,
        on_result: StorageEntriesCallback,
    },
    StorageClear(WebStorageKind),
}

impl PendingCommand {
    fn fail_detached(self) {
        match self {
            Self::EvalJsResult { on_result, .. } => {
                run_app_code(AppCode::EventHandler, || {
                    on_result(Err(WebViewError::Detached));
                });
            }
            Self::GetCookies { on_result, .. } => {
                run_app_code(AppCode::EventHandler, || {
                    on_result(Err(WebViewError::Detached));
                });
            }
            Self::StorageGet { on_result, .. } => {
                run_app_code(AppCode::EventHandler, || {
                    on_result(Err(WebViewError::Detached));
                });
            }
            Self::StorageKeys { on_result, .. } => {
                run_app_code(AppCode::EventHandler, || {
                    on_result(Err(WebViewError::Detached));
                });
            }
            Self::StorageEntries { on_result, .. } => {
                run_app_code(AppCode::EventHandler, || {
                    on_result(Err(WebViewError::Detached));
                });
            }
            _ => {}
        }
    }
}

struct Attached {
    instance: Weak<dyn WebViewInstance>,
    devtools_enabled: bool,
}

pub(crate) struct WebViewHandleInner {
    url: State<String>,
    url_signal: Signal<String>,
    title: State<String>,
    title_signal: Signal<String>,
    is_loading: State<bool>,
    is_loading_signal: Signal<bool>,
    progress: State<f32>,
    progress_signal: Signal<f32>,
    can_go_back: State<bool>,
    can_go_back_signal: Signal<bool>,
    can_go_forward: State<bool>,
    can_go_forward_signal: Signal<bool>,
    last_error: State<Option<WebViewError>>,
    last_error_signal: Signal<Option<WebViewError>>,
    attached: RefCell<Option<Attached>>,
    was_attached: Cell<bool>,
    pending: RefCell<VecDeque<PendingCommand>>,
}

impl WebViewHandleInner {
    fn new() -> Self {
        without_scope(|| {
            let url = State::new(String::new());
            let title = State::new(String::new());
            let is_loading = State::new(false);
            let progress = State::new(0.0_f32);
            let can_go_back = State::new(false);
            let can_go_forward = State::new(false);
            let last_error = State::new(None);

            Self {
                url,
                url_signal: Signal::from(url),
                title,
                title_signal: Signal::from(title),
                is_loading,
                is_loading_signal: Signal::from(is_loading),
                progress,
                progress_signal: Signal::from(progress),
                can_go_back,
                can_go_back_signal: Signal::from(can_go_back),
                can_go_forward,
                can_go_forward_signal: Signal::from(can_go_forward),
                last_error,
                last_error_signal: Signal::from(last_error),
                attached: RefCell::new(None),
                was_attached: Cell::new(false),
                pending: RefCell::new(VecDeque::new()),
            }
        })
    }

    pub(crate) fn attach(&self, instance: Weak<dyn WebViewInstance>, devtools_enabled: bool) {
        self.was_attached.set(true);
        *self.attached.borrow_mut() = Some(Attached {
            instance,
            devtools_enabled,
        });

        let queued: Vec<PendingCommand> = self.pending.borrow_mut().drain(..).collect();
        for cmd in queued {
            self.dispatch(cmd);
        }
    }

    pub(crate) fn detach(&self, instance: &Rc<dyn WebViewInstance>) {
        let mut slot = self.attached.borrow_mut();
        let matches = slot
            .as_ref()
            .and_then(|attached| attached.instance.upgrade())
            .is_some_and(|current| Rc::ptr_eq(&current, instance));

        if matches {
            *slot = None;
        }
    }

    pub(crate) fn is_attached(&self) -> bool {
        self.attached
            .borrow()
            .as_ref()
            .and_then(|a| a.instance.upgrade())
            .is_some()
    }

    pub(crate) fn set_url(&self, url: String) {
        if self.url.is_alive() && self.url.peek() != url {
            self.url.set(url);
        }
    }

    pub(crate) fn set_title(&self, title: String) {
        if self.title.is_alive() && self.title.peek() != title {
            self.title.set(title);
        }
    }

    pub(crate) fn set_loading(&self, loading: bool) {
        if self.is_loading.is_alive() && self.is_loading.peek() != loading {
            self.is_loading.set(loading);
        }
    }

    pub(crate) fn set_progress(&self, progress: f32) {
        let clamped = clamp_progress(progress);
        if self.progress.is_alive() && self.progress.peek().to_bits() != clamped.to_bits() {
            self.progress.set(clamped);
        }
    }

    pub(crate) fn set_history(&self, can_go_back: bool, can_go_forward: bool) {
        if self.can_go_back.is_alive() && self.can_go_back.peek() != can_go_back {
            self.can_go_back.set(can_go_back);
        }
        if self.can_go_forward.is_alive() && self.can_go_forward.peek() != can_go_forward {
            self.can_go_forward.set(can_go_forward);
        }
    }

    pub(crate) fn set_error(&self, error: Option<WebViewError>) {
        if self.last_error.is_alive() && self.last_error.peek() != error {
            self.last_error.set(error);
        }
    }

    fn dispatch(&self, cmd: PendingCommand) {
        let target = self
            .attached
            .borrow()
            .as_ref()
            .and_then(|a| a.instance.upgrade().map(|inst| (inst, a.devtools_enabled)));

        let Some((instance, devtools_enabled)) = target else {
            if self.was_attached.get() {
                cmd.fail_detached();
                return;
            }

            let mut queue = self.pending.borrow_mut();
            if queue.len() >= MAX_PENDING_COMMANDS
                && let Some(dropped) = queue.pop_front()
            {
                drop(queue);
                dropped.fail_detached();
                self.pending.borrow_mut().push_back(cmd);
                return;
            }
            queue.push_back(cmd);
            return;
        };

        match cmd {
            PendingCommand::LoadUrl(url) => instance.load_url(&url),
            PendingCommand::LoadUrlWithHeaders { url, headers } => {
                instance.load_url_with_headers(&url, &headers);
            }
            PendingCommand::LoadHtml { html, base_url } => {
                instance.load_html(&html, base_url.as_deref());
            }
            PendingCommand::GoBack => instance.go_back(),
            PendingCommand::GoForward => instance.go_forward(),
            PendingCommand::Reload => instance.reload(),
            PendingCommand::Stop => instance.stop(),
            PendingCommand::EvalJs(script) => instance.eval_js(&script),
            PendingCommand::EvalJsResult { script, on_result } => {
                instance.eval_js_result(&script, on_result);
            }
            PendingCommand::PostMessage(payload) => instance.post_message(&payload),
            PendingCommand::SetZoom(factor) => instance.set_zoom(factor),
            PendingCommand::OpenDevtools => {
                if devtools_enabled {
                    instance.open_devtools();
                }
            }
            PendingCommand::ClearData(kinds) => {
                if !kinds.is_empty() {
                    instance.clear_data(kinds);
                }
            }
            PendingCommand::GetCookies { url, on_result } => {
                instance.get_cookies(url.as_deref(), on_result);
            }
            PendingCommand::SetCookie(cookie) => instance.set_cookie(&cookie),
            PendingCommand::DeleteCookie { name, domain, path } => {
                instance.delete_cookie(&name, &domain, &path);
            }
            PendingCommand::ClearCookies => instance.clear_cookies(),
            PendingCommand::StorageGet {
                kind,
                key,
                on_result,
            } => instance.storage_get(kind, &key, on_result),
            PendingCommand::StorageSet { kind, key, value } => {
                instance.storage_set(kind, &key, &value);
            }
            PendingCommand::StorageRemove { kind, key } => instance.storage_remove(kind, &key),
            PendingCommand::StorageKeys { kind, on_result } => {
                instance.storage_keys(kind, on_result);
            }
            PendingCommand::StorageEntries { kind, on_result } => {
                instance.storage_entries(kind, on_result);
            }
            PendingCommand::StorageClear(kind) => instance.storage_clear(kind),
        }
    }
}

impl Drop for WebViewHandleInner {
    fn drop(&mut self) {
        let pending: Vec<PendingCommand> = self.pending.borrow_mut().drain(..).collect();
        for cmd in pending {
            cmd.fail_detached();
        }

        self.url_signal.dispose();
        self.title_signal.dispose();
        self.is_loading_signal.dispose();
        self.progress_signal.dispose();
        self.can_go_back_signal.dispose();
        self.can_go_forward_signal.dispose();
        self.last_error_signal.dispose();
        self.url.dispose();
        self.title.dispose();
        self.is_loading.dispose();
        self.progress.dispose();
        self.can_go_back.dispose();
        self.can_go_forward.dispose();
        self.last_error.dispose();
    }
}

struct DeadSignals {
    empty_string: Signal<String>,
    false_bool: Signal<bool>,
    zero_f32: Signal<f32>,
    none_error: Signal<Option<WebViewError>>,
}

thread_local! {
    static DEAD_SIGNALS: DeadSignals = without_scope(|| DeadSignals {
        empty_string: Signal::constant(String::new()),
        false_bool: Signal::constant(false),
        zero_f32: Signal::constant(0.0_f32),
        none_error: Signal::constant(None),
    });
}

/// Lightweight UI-thread controller attached to a [`WebView`](super::WebView) via
/// `.controller(handle)`.
///
/// `WebViewHandle` is `Copy`, lives as long as the reactive scope in which it was created
/// (preserving identity across `#[component]` updates just like `State`), and exposes reactive
/// read-only [`Signal`]s alongside imperative navigation, JS evaluation, messaging, and profile
/// data commands.
#[derive(Clone, Copy)]
pub struct WebViewHandle {
    inner: State<Rc<WebViewHandleInner>>,
}

impl PartialEq for WebViewHandle {
    fn eq(&self, other: &Self) -> bool {
        match (self.try_inner(), other.try_inner()) {
            (Some(a), Some(b)) => Rc::ptr_eq(&a, &b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Eq for WebViewHandle {}

impl std::fmt::Debug for WebViewHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebViewHandle")
            .field("attached", &self.is_attached())
            .finish()
    }
}

impl Default for WebViewHandle {
    #[track_caller]
    fn default() -> Self {
        Self::new()
    }
}

impl WebViewHandle {
    /// Creates a new webview controller handle.
    #[track_caller]
    pub fn new() -> Self {
        Self {
            inner: State::new(Rc::new(WebViewHandleInner::new())),
        }
    }

    pub(crate) fn try_inner(&self) -> Option<Rc<WebViewHandleInner>> {
        if !self.inner.is_alive() {
            return None;
        }

        Some(untrack(|| self.inner.peek()))
    }

    /// Whether this handle is currently attached to a live mounted webview.
    pub fn is_attached(&self) -> bool {
        self.try_inner().is_some_and(|inner| inner.is_attached())
    }

    /// Reactive signal holding the webview's current URL.
    pub fn url(&self) -> Signal<String> {
        self.try_inner().map_or_else(
            || DEAD_SIGNALS.with(|s| s.empty_string),
            |inner| inner.url_signal,
        )
    }

    /// Reactive signal holding the current document title.
    pub fn title(&self) -> Signal<String> {
        self.try_inner().map_or_else(
            || DEAD_SIGNALS.with(|s| s.empty_string),
            |inner| inner.title_signal,
        )
    }

    /// Reactive signal indicating whether the webview is currently loading.
    pub fn is_loading(&self) -> Signal<bool> {
        self.try_inner().map_or_else(
            || DEAD_SIGNALS.with(|s| s.false_bool),
            |inner| inner.is_loading_signal,
        )
    }

    /// Reactive signal holding estimated load progress in `0.0..=1.0`.
    pub fn progress(&self) -> Signal<f32> {
        self.try_inner().map_or_else(
            || DEAD_SIGNALS.with(|s| s.zero_f32),
            |inner| inner.progress_signal,
        )
    }

    /// Reactive signal indicating whether backward session history navigation is available.
    pub fn can_go_back(&self) -> Signal<bool> {
        self.try_inner().map_or_else(
            || DEAD_SIGNALS.with(|s| s.false_bool),
            |inner| inner.can_go_back_signal,
        )
    }

    /// Reactive signal indicating whether forward session history navigation is available.
    pub fn can_go_forward(&self) -> Signal<bool> {
        self.try_inner().map_or_else(
            || DEAD_SIGNALS.with(|s| s.false_bool),
            |inner| inner.can_go_forward_signal,
        )
    }

    /// Reactive signal holding the most recent backend or validation error, if any.
    pub fn last_error(&self) -> Signal<Option<WebViewError>> {
        self.try_inner().map_or_else(
            || DEAD_SIGNALS.with(|s| s.none_error),
            |inner| inner.last_error_signal,
        )
    }

    /// Navigates the webview to `url`. Invalid URLs are rejected without panicking and recorded in
    /// [`last_error`](Self::last_error).
    pub fn load_url(&self, url: impl AsRef<str>) {
        let Some(inner) = self.try_inner() else {
            return;
        };

        match validate_url(url.as_ref()) {
            Ok(valid) => {
                inner.set_error(None);
                inner.dispatch(PendingCommand::LoadUrl(valid.to_owned()));
            }
            Err(err) => {
                inner.set_error(Some(err));
            }
        }
    }

    /// Renders inline `html` in the webview, optionally resolving relative links against
    /// `base_url`.
    pub fn load_html(&self, html: impl AsRef<str>, base_url: Option<&str>) {
        let Some(inner) = self.try_inner() else {
            return;
        };

        let validated_base = match base_url {
            Some(base) => match validate_url(base) {
                Ok(valid) => Some(valid.to_owned()),
                Err(err) => {
                    inner.set_error(Some(err));
                    return;
                }
            },
            None => None,
        };

        inner.set_error(None);
        inner.dispatch(PendingCommand::LoadHtml {
            html: html.as_ref().to_owned(),
            base_url: validated_base,
        });
    }

    /// Navigates backward in session history.
    pub fn go_back(&self) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::GoBack);
        }
    }

    /// Navigates forward in session history.
    pub fn go_forward(&self) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::GoForward);
        }
    }

    /// Reloads the current page.
    pub fn reload(&self) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::Reload);
        }
    }

    /// Stops an in-progress load.
    pub fn stop(&self) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::Stop);
        }
    }

    /// Evaluates JavaScript without returning a result.
    pub fn eval_js(&self, script: impl AsRef<str>) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::EvalJs(script.as_ref().to_owned()));
        }
    }

    /// Evaluates JavaScript and delivers the JSON-serialized result asynchronously on the UI
    /// thread.
    pub fn eval_js_result(
        &self,
        script: impl AsRef<str>,
        on_result: impl FnOnce(Result<String, WebViewError>) + 'static,
    ) {
        let Some(inner) = self.try_inner() else {
            run_app_code(AppCode::EventHandler, || {
                on_result(Err(WebViewError::Detached));
            });
            return;
        };

        let boxed: EvalResultCallback = Box::new(move |res| {
            run_app_code(AppCode::EventHandler, || {
                on_result(res);
            });
        });

        inner.dispatch(PendingCommand::EvalJsResult {
            script: script.as_ref().to_owned(),
            on_result: boxed,
        });
    }

    /// Posts a string payload to page JavaScript (`window.elegance.onMessage`).
    ///
    /// Payloads larger than [`MAX_IPC_BYTES`](super::MAX_IPC_BYTES) are rejected without panicking
    /// and recorded in [`last_error`](Self::last_error).
    pub fn post_message(&self, payload: impl AsRef<str>) {
        let Some(inner) = self.try_inner() else {
            return;
        };

        match validate_ipc_payload(payload.as_ref()) {
            Ok(valid) => {
                inner.set_error(None);
                inner.dispatch(PendingCommand::PostMessage(valid.to_owned()));
            }
            Err(err) => {
                inner.set_error(Some(err));
            }
        }
    }

    /// Sets the page zoom factor (clamped to `0.25..=5.0`; non-finite or non-positive values reset
    /// to `1.0`).
    pub fn set_zoom(&self, factor: f64) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::SetZoom(clamp_zoom(factor)));
        }
    }

    /// Opens developer tools for this webview. This is a no-op unless `.devtools(true)` was
    /// enabled on the mounted [`WebView`](super::WebView).
    pub fn open_devtools(&self) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::OpenDevtools);
        }
    }

    /// Navigates the webview to `url` with additional HTTP request `headers`.
    ///
    /// Invalid URLs or headers are rejected without panicking and recorded in
    /// [`last_error`](Self::last_error).
    pub fn load_url_with_headers(
        &self,
        url: impl AsRef<str>,
        headers: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) {
        let Some(inner) = self.try_inner() else {
            return;
        };

        let valid_url = match validate_url(url.as_ref()) {
            Ok(valid) => valid.to_owned(),
            Err(err) => {
                inner.set_error(Some(err));
                return;
            }
        };

        let collected: Vec<(String, String)> = headers
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        if let Err(err) = validate_headers(&collected) {
            inner.set_error(Some(err));
            return;
        }

        inner.set_error(None);
        inner.dispatch(PendingCommand::LoadUrlWithHeaders {
            url: valid_url,
            headers: collected,
        });
    }

    /// Clears the selected browsing data categories (`COOKIES`, `CACHE`, `STORAGE`, or `ALL`) for
    /// the webview's active profile.
    pub fn clear_data(&self, kinds: WebViewDataKinds) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::ClearData(kinds));
        }
    }

    /// Queries cookies from the active profile's native cookie jar (including `HttpOnly` cookies
    /// on desktop backends).
    ///
    /// Pass `Some(url)` to filter cookies matching that URL, or `None` to retrieve all cookies in
    /// the profile. Results are delivered asynchronously on the UI thread.
    pub fn cookies(
        &self,
        url: Option<&str>,
        on_result: impl FnOnce(Result<Vec<WebViewCookie>, WebViewError>) + 'static,
    ) {
        let Some(inner) = self.try_inner() else {
            run_app_code(AppCode::EventHandler, || {
                on_result(Err(WebViewError::Detached));
            });
            return;
        };

        let validated_url = match url {
            Some(u) => match validate_url(u) {
                Ok(valid) => Some(valid.to_owned()),
                Err(err) => {
                    inner.set_error(Some(err.clone()));
                    run_app_code(AppCode::EventHandler, || {
                        on_result(Err(err));
                    });
                    return;
                }
            },
            None => None,
        };

        let boxed: CookiesCallback = Box::new(move |res| {
            run_app_code(AppCode::EventHandler, || {
                on_result(res);
            });
        });

        inner.dispatch(PendingCommand::GetCookies {
            url: validated_url,
            on_result: boxed,
        });
    }

    /// Inserts or updates a cookie in the active profile's native cookie jar.
    ///
    /// Calling this before the [`WebView`](super::WebView) mounts queues the write and flushes it
    /// before the initial navigation so pre-seeded cookies are sent on the first request.
    pub fn set_cookie(&self, cookie: WebViewCookie) {
        let Some(inner) = self.try_inner() else {
            return;
        };

        if let Err(err) = validate_cookie(&cookie) {
            inner.set_error(Some(err));
            return;
        }

        inner.set_error(None);
        inner.dispatch(PendingCommand::SetCookie(cookie));
    }

    /// Deletes cookies matching `name`, `domain`, and `path` from the active profile's cookie jar.
    pub fn delete_cookie(
        &self,
        name: impl AsRef<str>,
        domain: impl AsRef<str>,
        path: impl AsRef<str>,
    ) {
        let Some(inner) = self.try_inner() else {
            return;
        };

        let (name, domain, path) = (name.as_ref(), domain.as_ref(), path.as_ref());
        if let Err(err) = validate_cookie_delete(name, domain, path) {
            inner.set_error(Some(err));
            return;
        }

        inner.set_error(None);
        inner.dispatch(PendingCommand::DeleteCookie {
            name: name.to_owned(),
            domain: domain.to_owned(),
            path: path.to_owned(),
        });
    }

    /// Deletes all cookies from the active profile's cookie jar.
    pub fn clear_cookies(&self) {
        if let Some(inner) = self.try_inner() {
            inner.dispatch(PendingCommand::ClearCookies);
        }
    }

    /// Returns a lightweight `Copy` handle for reading and mutating `window.localStorage` in the
    /// current document's origin.
    pub fn local_storage(&self) -> WebStorageHandle {
        WebStorageHandle {
            handle: *self,
            kind: WebStorageKind::Local,
        }
    }

    /// Returns a lightweight `Copy` handle for reading and mutating `window.sessionStorage` in the
    /// current document's origin.
    pub fn session_storage(&self) -> WebStorageHandle {
        WebStorageHandle {
            handle: *self,
            kind: WebStorageKind::Session,
        }
    }
}

/// Scoped handle for interacting with `window.localStorage` or `window.sessionStorage` of a
/// [`WebViewHandle`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WebStorageHandle {
    handle: WebViewHandle,
    kind: WebStorageKind,
}

impl std::fmt::Debug for WebStorageHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebStorageHandle")
            .field("kind", &self.kind)
            .field("attached", &self.handle.is_attached())
            .finish()
    }
}

impl WebStorageHandle {
    /// Which web storage area (`Local` or `Session`) this handle targets.
    pub fn kind(&self) -> WebStorageKind {
        self.kind
    }

    /// Reads the value stored under `key` asynchronously on the UI thread.
    pub fn get(
        &self,
        key: impl AsRef<str>,
        on_result: impl FnOnce(Result<Option<String>, WebViewError>) + 'static,
    ) {
        let Some(inner) = self.handle.try_inner() else {
            run_app_code(AppCode::EventHandler, || {
                on_result(Err(WebViewError::Detached));
            });
            return;
        };

        let key = match validate_storage_str(key.as_ref()) {
            Ok(valid) => valid.to_owned(),
            Err(err) => {
                inner.set_error(Some(err.clone()));
                run_app_code(AppCode::EventHandler, || {
                    on_result(Err(err));
                });
                return;
            }
        };

        let boxed: StorageGetCallback = Box::new(move |res| {
            run_app_code(AppCode::EventHandler, || {
                on_result(res);
            });
        });

        inner.dispatch(PendingCommand::StorageGet {
            kind: self.kind,
            key,
            on_result: boxed,
        });
    }

    /// Writes `value` under `key`.
    pub fn set(&self, key: impl AsRef<str>, value: impl AsRef<str>) {
        let Some(inner) = self.handle.try_inner() else {
            return;
        };

        let key = match validate_storage_str(key.as_ref()) {
            Ok(valid) => valid.to_owned(),
            Err(err) => {
                inner.set_error(Some(err));
                return;
            }
        };
        let value = match validate_storage_str(value.as_ref()) {
            Ok(valid) => valid.to_owned(),
            Err(err) => {
                inner.set_error(Some(err));
                return;
            }
        };

        inner.set_error(None);
        inner.dispatch(PendingCommand::StorageSet {
            kind: self.kind,
            key,
            value,
        });
    }

    /// Removes `key` from storage.
    pub fn remove(&self, key: impl AsRef<str>) {
        let Some(inner) = self.handle.try_inner() else {
            return;
        };

        let key = match validate_storage_str(key.as_ref()) {
            Ok(valid) => valid.to_owned(),
            Err(err) => {
                inner.set_error(Some(err));
                return;
            }
        };

        inner.set_error(None);
        inner.dispatch(PendingCommand::StorageRemove {
            kind: self.kind,
            key,
        });
    }

    /// Lists all keys currently stored in this storage area asynchronously on the UI thread.
    pub fn keys(&self, on_result: impl FnOnce(Result<Vec<String>, WebViewError>) + 'static) {
        let Some(inner) = self.handle.try_inner() else {
            run_app_code(AppCode::EventHandler, || {
                on_result(Err(WebViewError::Detached));
            });
            return;
        };

        let boxed: StorageKeysCallback = Box::new(move |res| {
            run_app_code(AppCode::EventHandler, || {
                on_result(res);
            });
        });

        inner.dispatch(PendingCommand::StorageKeys {
            kind: self.kind,
            on_result: boxed,
        });
    }

    /// Lists all `(key, value)` entries in this storage area asynchronously on the UI thread.
    pub fn entries(
        &self,
        on_result: impl FnOnce(Result<Vec<(String, String)>, WebViewError>) + 'static,
    ) {
        let Some(inner) = self.handle.try_inner() else {
            run_app_code(AppCode::EventHandler, || {
                on_result(Err(WebViewError::Detached));
            });
            return;
        };

        let boxed: StorageEntriesCallback = Box::new(move |res| {
            run_app_code(AppCode::EventHandler, || {
                on_result(res);
            });
        });

        inner.dispatch(PendingCommand::StorageEntries {
            kind: self.kind,
            on_result: boxed,
        });
    }

    /// Clears all entries in this storage area.
    pub fn clear(&self) {
        if let Some(inner) = self.handle.try_inner() {
            inner.dispatch(PendingCommand::StorageClear(self.kind));
        }
    }
}
