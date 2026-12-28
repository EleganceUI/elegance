//! Sandboxed `<iframe>` webview backend for WebAssembly (`wasm32`) builds.
//!
//! Browsers restrict cross-origin `<iframe>` access under the same-origin policy:
//! - Target sites sending `X-Frame-Options: DENY` or restrictive `CSP frame-ancestors` cannot be
//!   framed in any browser.
//! - `eval_js` / `eval_js_result` and history navigation (`go_back` / `go_forward`) only succeed
//!   for same-origin frames and `srcdoc` HTML; cross-origin frames return
//!   [`WebViewError::Unsupported`] cleanly without panicking.
//! - Bidirectional messaging uses `window.postMessage` with a `window.elegance` shim injected into
//!   `srcdoc` documents.

use super::dom::{document, window as browser_window};
use super::listen::Listener;
use crate::webview::json::{
    parse_json_optional_string, parse_json_string_array, parse_json_string_pairs,
    storage_clear_script, storage_entries_script, storage_get_script, storage_keys_script,
    storage_remove_script, storage_set_script,
};
use crate::webview::{
    CookieSameSite, CookiesCallback, MAX_IPC_BYTES, NavigationDecision, NavigationDecisionRequest,
    StorageEntriesCallback, StorageGetCallback, StorageKeysCallback, WebStorageKind,
    WebViewBackend, WebViewBounds, WebViewCallbacks, WebViewConfig, WebViewCookie,
    WebViewDataKinds, WebViewError, WebViewInstance, WebViewLoadEvent, WebViewSource, clamp_zoom,
    escape_html_attr, validate_url,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlDivElement, HtmlIFrameElement, MessageEvent};

/// Marker property used on `window.postMessage` envelopes between host and iframe.
const BRIDGE_TAG: &str = "__elegance_webview_msg__";

/// Injected into `srcdoc` HTML documents to expose `window.elegance.postMessage` and
/// `window.elegance.onMessage`.
const IFRAME_IPC_BRIDGE_SCRIPT: &str = r#"<script>(function(){
  if (window.elegance && window.elegance.__installed) { return; }
  const listeners = [];
  window.elegance = {
    __installed: true,
    postMessage: function(payload) {
      const text = typeof payload === 'string' ? payload : JSON.stringify(payload);
      window.parent.postMessage({ __elegance_webview_msg__: true, payload: text }, '*');
    },
    onMessage: function(callback) {
      if (typeof callback === 'function') { listeners.push(callback); }
    }
  };
  window.addEventListener('message', function(event) {
    const data = event && event.data;
    if (data && data.__elegance_webview_msg__ === true && typeof data.payload === 'string') {
      for (let i = 0; i < listeners.length; i++) {
        try { listeners[i](data.payload); } catch (_) {}
      }
    }
  });
})();</script>"#;

/// Web backend hosting sandboxed `<iframe>` elements inside the app's DOM mount element.
pub(in crate::web::browser) struct WebIframeBackend {
    mount: Element,
}

impl WebIframeBackend {
    pub(in crate::web::browser) fn new(mount: Element) -> Self {
        Self { mount }
    }
}

impl WebViewBackend for WebIframeBackend {
    fn create(
        &self,
        config: WebViewConfig,
        callbacks: WebViewCallbacks,
    ) -> Result<Box<dyn WebViewInstance>, WebViewError> {
        let doc = document().map_err(|e| WebViewError::Platform(e.to_string()))?;

        // Ensure the mount container establishes a positioning context for absolute overlays.
        if let Some(mount_html) = self.mount.dyn_ref::<web_sys::HtmlElement>() {
            let current_pos = mount_html.style().get_property_value("position").ok();
            if current_pos.as_deref().unwrap_or("").is_empty()
                || current_pos.as_deref() == Some("static")
            {
                let _ = mount_html.style().set_property("position", "relative");
            }
        }

        let container: HtmlDivElement = doc
            .create_element("div")
            .map_err(|e| WebViewError::Platform(format!("failed to create container div: {e:?}")))?
            .dyn_into()
            .map_err(|_| WebViewError::Platform("container is not an HtmlDivElement".to_owned()))?;

        container.style().set_css_text(
            "position:absolute;left:0;top:0;width:0;height:0;overflow:hidden;display:none;z-index:1;pointer-events:auto;",
        );

        let iframe: HtmlIFrameElement = doc
            .create_element("iframe")
            .map_err(|e| WebViewError::Platform(format!("failed to create iframe: {e:?}")))?
            .dyn_into()
            .map_err(|_| {
                WebViewError::Platform("element is not an HtmlIFrameElement".to_owned())
            })?;

        let _ = iframe.set_attribute(
            "sandbox",
            "allow-scripts allow-forms allow-popups allow-same-origin",
        );
        let _ = iframe.set_attribute("referrerpolicy", "strict-origin-when-cross-origin");
        let bg = if config.transparent {
            "transparent"
        } else {
            "#ffffff"
        };
        iframe.style().set_css_text(&format!(
            "position:absolute;left:0;top:0;width:0;height:0;border:none;margin:0;padding:0;background:{bg};"
        ));

        container
            .append_child(&iframe)
            .map_err(|e| WebViewError::Platform(format!("failed to attach iframe: {e:?}")))?;
        self.mount.append_child(&container).map_err(|e| {
            WebViewError::Platform(format!("failed to mount iframe container: {e:?}"))
        })?;

        let current_url = Rc::new(RefCell::new(String::new()));
        let destroyed = Rc::new(Cell::new(false));
        let zoom = Rc::new(Cell::new(1.0_f64));
        let last_bounds = Rc::new(Cell::new(WebViewBounds::default()));
        let init_scripts = config.init_scripts;

        let mut listeners = Vec::new();

        // Listen for iframe `load` completion.
        {
            let callbacks = callbacks.clone();
            let iframe_ref = iframe.clone();
            let current_url = current_url.clone();
            let destroyed = destroyed.clone();
            if let Ok(listener) =
                Listener::new(&iframe, "load", true, move |_event: web_sys::Event| {
                    if destroyed.get() {
                        return;
                    }

                    // Best-effort read of same-origin title/URL; cross-origin throws SecurityError.
                    if let Some(doc) = iframe_ref.content_document() {
                        let title = doc.title();
                        if !title.is_empty() {
                            (callbacks.on_title_change)(title);
                        }
                        if let Ok(url) = doc.url()
                            && !url.is_empty()
                            && url != "about:srcdoc"
                        {
                            *current_url.borrow_mut() = url.clone();
                            (callbacks.on_url_change)(url);
                        }
                    }

                    let url = current_url.borrow().clone();
                    (callbacks.on_loading_change)(false);
                    (callbacks.on_progress_change)(1.0);
                    (callbacks.on_load_state)(WebViewLoadEvent::Finished { url });
                })
            {
                listeners.push(listener);
            }
        }

        // Listen for `window.postMessage` from this iframe.
        if let Ok(win) = browser_window() {
            let callbacks = callbacks.clone();
            let iframe_ref = iframe.clone();
            let destroyed = destroyed.clone();
            if let Ok(listener) =
                Listener::new(&win, "message", true, move |msg_event: MessageEvent| {
                    if destroyed.get() {
                        return;
                    }
                    let Some(content_win) = iframe_ref.content_window() else {
                        return;
                    };
                    let Some(source) = msg_event.source() else {
                        return;
                    };
                    let source_val: &wasm_bindgen::JsValue = source.as_ref();
                    let win_val: &wasm_bindgen::JsValue = content_win.as_ref();
                    if source_val != win_val {
                        return;
                    }

                    let data = msg_event.data();
                    let payload = if let Some(s) = data.as_string() {
                        Some(s)
                    } else if data.is_object() {
                        let tag = js_sys::Reflect::get(&data, &BRIDGE_TAG.into()).ok();
                        if tag.and_then(|v| v.as_bool()) == Some(true) {
                            js_sys::Reflect::get(&data, &"payload".into())
                                .ok()
                                .and_then(|v| v.as_string())
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    if let Some(payload) = payload
                        && payload.len() <= MAX_IPC_BYTES
                    {
                        (callbacks.on_message)(&payload);
                    }
                })
            {
                listeners.push(listener);
            }
        }

        // Track focus entering the iframe container.
        {
            let callbacks = callbacks.clone();
            let destroyed = destroyed.clone();
            if let Ok(listener) = Listener::new(&iframe, "focus", true, move |_: web_sys::Event| {
                if !destroyed.get() {
                    (callbacks.on_focus_change)(true);
                }
            }) {
                listeners.push(listener);
            }
        }

        let instance = WebIframeInstance {
            container,
            iframe,
            callbacks,
            init_scripts,
            current_url,
            destroyed,
            zoom,
            last_bounds,
            listeners: RefCell::new(listeners),
        };

        match config.initial_source {
            WebViewSource::Url(url) => instance.load_url(&url),
            WebViewSource::Html { html, base_url } => {
                instance.load_html(&html, base_url.as_deref());
            }
            WebViewSource::Blank => {}
        }

        Ok(Box::new(instance))
    }
}

struct WebIframeInstance {
    container: HtmlDivElement,
    iframe: HtmlIFrameElement,
    callbacks: WebViewCallbacks,
    init_scripts: Vec<String>,
    current_url: Rc<RefCell<String>>,
    destroyed: Rc<Cell<bool>>,
    zoom: Rc<Cell<f64>>,
    last_bounds: Rc<Cell<WebViewBounds>>,
    listeners: RefCell<Vec<Listener>>,
}

impl WebIframeInstance {
    fn apply_geometry(&self, bounds: WebViewBounds) {
        if self.destroyed.get() {
            return;
        }

        let style = self.container.style();
        if !bounds.visible || bounds.visible_rect.is_empty() {
            let _ = style.set_property("display", "none");
            return;
        }

        let vx = bounds.visible_rect.x;
        let vy = bounds.visible_rect.y;
        let vw = bounds.visible_rect.width.max(0.0);
        let vh = bounds.visible_rect.height.max(0.0);

        let _ = style.set_property("display", "block");
        let _ = style.set_property("left", &format!("{vx}px"));
        let _ = style.set_property("top", &format!("{vy}px"));
        let _ = style.set_property("width", &format!("{vw}px"));
        let _ = style.set_property("height", &format!("{vh}px"));

        let zoom = self.zoom.get();
        let dx = bounds.drawn_frame.x - vx;
        let dy = bounds.drawn_frame.y - vy;
        let dw = (f64::from(bounds.drawn_frame.width.max(0.0)) / zoom).max(0.0);
        let dh = (f64::from(bounds.drawn_frame.height.max(0.0)) / zoom).max(0.0);

        let iframe_style = self.iframe.style();
        let _ = iframe_style.set_property("left", &format!("{dx}px"));
        let _ = iframe_style.set_property("top", &format!("{dy}px"));
        let _ = iframe_style.set_property("width", &format!("{dw}px"));
        let _ = iframe_style.set_property("height", &format!("{dh}px"));

        if (zoom - 1.0).abs() > f64::EPSILON {
            let _ = iframe_style.set_property("transform", &format!("scale({zoom})"));
            let _ = iframe_style.set_property("transform-origin", "0 0");
        } else {
            let _ = iframe_style.remove_property("transform");
            let _ = iframe_style.remove_property("transform-origin");
        }
    }

    fn build_srcdoc(&self, html: &str, base_url: Option<&str>) -> String {
        let mut head_injection = String::new();
        if let Some(base) = base_url {
            head_injection.push_str("<base href=\"");
            head_injection.push_str(&escape_html_attr(base));
            head_injection.push_str("\">");
        }
        head_injection.push_str(IFRAME_IPC_BRIDGE_SCRIPT);
        for script in &self.init_scripts {
            head_injection.push_str("<script>");
            head_injection.push_str(&script.replace("</script", "<\\/script"));
            head_injection.push_str("</script>");
        }

        // Inject immediately after `<head>` when present, otherwise prepend.
        let lower = html.to_ascii_lowercase();
        if let Some(idx) = lower.find("<head>") {
            let insert_at = idx + "<head>".len();
            let mut out = String::with_capacity(html.len() + head_injection.len());
            out.push_str(&html[..insert_at]);
            out.push_str(&head_injection);
            out.push_str(&html[insert_at..]);
            out
        } else {
            format!("{head_injection}{html}")
        }
    }
}

impl WebViewInstance for WebIframeInstance {
    fn set_bounds(&self, bounds: WebViewBounds) {
        self.last_bounds.set(bounds);
        self.apply_geometry(bounds);
    }

    fn set_transparent(&self, transparent: bool) {
        if self.destroyed.get() {
            return;
        }
        let bg = if transparent {
            "transparent"
        } else {
            "#ffffff"
        };
        let _ = self.iframe.style().set_property("background", bg);
    }

    fn load_url(&self, url: &str) {
        if self.destroyed.get() {
            return;
        }

        let Ok(url) = validate_url(url) else {
            return;
        };

        let decision = (self.callbacks.on_navigate)(&NavigationDecisionRequest {
            url: url.to_owned(),
            is_main_frame: true,
            is_user_initiated: false,
        });
        match decision {
            NavigationDecision::Allow => {}
            // `OpenExternal` is already dispatched by the view layer's `on_navigate` wrapper.
            NavigationDecision::Cancel | NavigationDecision::OpenExternal => return,
        }

        *self.current_url.borrow_mut() = url.to_owned();
        (self.callbacks.on_url_change)(url.to_owned());
        (self.callbacks.on_loading_change)(true);
        (self.callbacks.on_progress_change)(0.1);
        (self.callbacks.on_load_state)(WebViewLoadEvent::Started {
            url: url.to_owned(),
        });

        let _ = self.iframe.remove_attribute("srcdoc");
        self.iframe.set_src(url);
    }

    fn load_url_with_headers(&self, url: &str, _headers: &[(String, String)]) {
        // Browsers cannot attach custom HTTP request headers to an `<iframe>` navigation.
        self.load_url(url);
    }

    fn load_html(&self, html: &str, base_url: Option<&str>) {
        if self.destroyed.get() {
            return;
        }

        let effective_url = base_url.unwrap_or("about:srcdoc").to_owned();
        *self.current_url.borrow_mut() = effective_url.clone();
        (self.callbacks.on_url_change)(effective_url.clone());
        (self.callbacks.on_loading_change)(true);
        (self.callbacks.on_progress_change)(0.1);
        (self.callbacks.on_load_state)(WebViewLoadEvent::Started { url: effective_url });

        let srcdoc = self.build_srcdoc(html, base_url);
        let _ = self.iframe.remove_attribute("src");
        self.iframe.set_srcdoc(&srcdoc);
    }

    fn go_back(&self) {
        if self.destroyed.get() {
            return;
        }
        if let Some(win) = self.iframe.content_window()
            && let Ok(history) = win.history()
        {
            let _ = history.back();
        }
    }

    fn go_forward(&self) {
        if self.destroyed.get() {
            return;
        }
        if let Some(win) = self.iframe.content_window()
            && let Ok(history) = win.history()
        {
            let _ = history.forward();
        }
    }

    fn reload(&self) {
        if self.destroyed.get() {
            return;
        }
        if let Some(win) = self.iframe.content_window()
            && win.location().reload().is_ok()
        {
            return;
        }
        // Fallback for cross-origin iframes: reassign `src`.
        let src = self.iframe.src();
        if !src.is_empty() {
            self.iframe.set_src(&src);
        }
    }

    fn stop(&self) {
        // Browsers do not expose `window.stop()` safely across iframe origins.
    }

    fn eval_js(&self, script: &str) {
        self.eval_js_result(script, Box::new(|_| {}));
    }

    fn eval_js_result(&self, script: &str, on_result: crate::webview::EvalResultCallback) {
        if self.destroyed.get() {
            on_result(Err(WebViewError::Detached));
            return;
        }

        let Some(content_win) = self.iframe.content_window() else {
            on_result(Err(WebViewError::Unsupported(
                "iframe content window is unavailable".to_owned(),
            )));
            return;
        };

        // Accessing `contentWindow.eval` fails cleanly with a JS exception on cross-origin frames.
        let eval_fn = match js_sys::Reflect::get(&content_win, &"eval".into()) {
            Ok(val) => match val.dyn_into::<js_sys::Function>() {
                Ok(func) => func,
                Err(_) => {
                    on_result(Err(WebViewError::Unsupported(
                        "cross-origin eval_js is blocked by browser same-origin policy".to_owned(),
                    )));
                    return;
                }
            },
            Err(_) => {
                on_result(Err(WebViewError::Unsupported(
                    "cross-origin eval_js is blocked by browser same-origin policy".to_owned(),
                )));
                return;
            }
        };

        match eval_fn.call1(&content_win, &script.into()) {
            Ok(value) => {
                let serialized = js_sys::JSON::stringify(&value)
                    .ok()
                    .and_then(|s| s.as_string())
                    .unwrap_or_else(|| "null".to_owned());
                on_result(Ok(serialized));
            }
            Err(err) => {
                on_result(Err(WebViewError::ScriptFailed(format!("{err:?}"))));
            }
        }
    }

    fn post_message(&self, payload: &str) {
        if self.destroyed.get() || payload.len() > MAX_IPC_BYTES {
            return;
        }
        let Some(content_win) = self.iframe.content_window() else {
            return;
        };

        let envelope = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&envelope, &BRIDGE_TAG.into(), &true.into());
        let _ = js_sys::Reflect::set(&envelope, &"payload".into(), &payload.into());
        let _ = content_win.post_message(&envelope, "*");
    }

    fn set_zoom(&self, factor: f64) {
        self.zoom.set(clamp_zoom(factor));
        self.apply_geometry(self.last_bounds.get());
    }

    fn open_devtools(&self) {
        // Browsers do not allow web content to open browser DevTools programmatically.
    }

    fn clear_data(&self, _kinds: WebViewDataKinds) {
        // Browsers do not allow clearing third-party iframe storage from JavaScript.
    }

    fn get_cookies(&self, _url: Option<&str>, on_result: CookiesCallback) {
        if self.destroyed.get() {
            on_result(Err(WebViewError::Detached));
            return;
        }
        // Only same-origin frames expose `document.cookie` (and never `HttpOnly` cookies).
        self.eval_js_result(
            "(function(){ return document.cookie || ''; })()",
            Box::new(
                move |res| match res.and_then(|json| parse_json_optional_string(&json)) {
                    Ok(Some(raw)) => {
                        let mut out = Vec::new();
                        for pair in raw.split(';') {
                            let pair = pair.trim();
                            if let Some((name, value)) = pair.split_once('=') {
                                out.push(WebViewCookie {
                                    name: name.trim().to_owned(),
                                    value: value.trim().to_owned(),
                                    domain: String::new(),
                                    path: "/".to_owned(),
                                    expires: None,
                                    http_only: false,
                                    secure: false,
                                    same_site: CookieSameSite::Lax,
                                });
                            }
                        }
                        on_result(Ok(out));
                    }
                    Ok(None) => on_result(Ok(Vec::new())),
                    Err(err) => on_result(Err(err)),
                },
            ),
        );
    }

    fn set_cookie(&self, cookie: &WebViewCookie) {
        if self.destroyed.get() || cookie.http_only {
            return;
        }
        let mut header = format!("{}={}; path={}", cookie.name, cookie.value, cookie.path);
        if !cookie.domain.is_empty() {
            header.push_str("; domain=");
            header.push_str(&cookie.domain);
        }
        if cookie.secure {
            header.push_str("; Secure");
        }
        header.push_str(match cookie.same_site {
            CookieSameSite::None => "; SameSite=None",
            CookieSameSite::Lax => "; SameSite=Lax",
            CookieSameSite::Strict => "; SameSite=Strict",
        });
        let encoded = crate::webview::json::encode_json_string(&header);
        let script = match cookie.expires {
            Some(secs) => {
                let ms = (secs as f64) * 1000.0;
                format!(
                    "(function(){{ document.cookie = {encoded} + '; expires=' + new Date({ms}).toUTCString(); }})()"
                )
            }
            None => format!("(function(){{ document.cookie = {encoded}; }})()"),
        };
        self.eval_js(&script);
    }

    fn delete_cookie(&self, name: &str, domain: &str, path: &str) {
        if self.destroyed.get() {
            return;
        }
        let mut header = format!("{name}=; Max-Age=0; path={path}");
        if !domain.is_empty() {
            header.push_str("; domain=");
            header.push_str(domain);
        }
        let encoded = crate::webview::json::encode_json_string(&header);
        self.eval_js(&format!("(function(){{ document.cookie = {encoded}; }})()"));
    }

    fn clear_cookies(&self) {
        if self.destroyed.get() {
            return;
        }
        self.eval_js(
            "(function(){ const parts = (document.cookie || '').split(';'); for (let i = 0; i < parts.length; i++) { const eq = parts[i].indexOf('='); const n = (eq > -1 ? parts[i].slice(0, eq) : parts[i]).trim(); if (n) { document.cookie = n + '=; Max-Age=0; path=/'; } } })()",
        );
    }

    fn storage_get(&self, kind: WebStorageKind, key: &str, on_result: StorageGetCallback) {
        let script = storage_get_script(kind, key);
        self.eval_js_result(
            &script,
            Box::new(move |res| {
                on_result(res.and_then(|json| parse_json_optional_string(&json)));
            }),
        );
    }

    fn storage_set(&self, kind: WebStorageKind, key: &str, value: &str) {
        let script = storage_set_script(kind, key, value);
        self.eval_js(&script);
    }

    fn storage_remove(&self, kind: WebStorageKind, key: &str) {
        let script = storage_remove_script(kind, key);
        self.eval_js(&script);
    }

    fn storage_keys(&self, kind: WebStorageKind, on_result: StorageKeysCallback) {
        let script = storage_keys_script(kind);
        self.eval_js_result(
            &script,
            Box::new(move |res| {
                on_result(res.and_then(|json| parse_json_string_array(&json)));
            }),
        );
    }

    fn storage_entries(&self, kind: WebStorageKind, on_result: StorageEntriesCallback) {
        let script = storage_entries_script(kind);
        self.eval_js_result(
            &script,
            Box::new(move |res| {
                on_result(res.and_then(|json| parse_json_string_pairs(&json)));
            }),
        );
    }

    fn storage_clear(&self, kind: WebStorageKind) {
        let script = storage_clear_script(kind);
        self.eval_js(&script);
    }

    fn focus(&self) {
        if !self.destroyed.get() {
            let _ = self.iframe.focus();
        }
    }

    fn blur(&self) {
        if !self.destroyed.get() {
            let _ = self.iframe.blur();
        }
    }

    fn destroy(&self) {
        if self.destroyed.replace(true) {
            return;
        }
        self.listeners.borrow_mut().clear();
        self.container.remove();
    }
}

impl Drop for WebIframeInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}
