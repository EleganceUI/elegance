//! macOS embedded webview backend using AppKit + WebKit (`WKWebView`).
//!
//! Each mounted webview creates a flipped, clipping container `NSView` (`ElgWebViewClipView`)
//! parented to the Elegance window's `NSView` and hosts a `WKWebView` subclass (`ElgWKWebView`)
//! inside it. Positioning the container at `visible_rect` (`frame_in_sight`) and offsetting the
//! `WKWebView` by `drawn_frame - visible_rect` provides smooth clipped scrolling without page
//! reflow.

mod cookies;
mod delegates;

use self::delegates::{ElgSchemeHandler, ElgWebViewDelegate};
use crate::webview::json::{
    encode_json_string, parse_json_optional_string, parse_json_string_array,
    parse_json_string_pairs, storage_clear_script, storage_entries_script, storage_get_script,
    storage_keys_script, storage_remove_script, storage_set_script,
};
use crate::webview::{
    AutoplayPolicy, CookiesCallback, EvalResultCallback, StorageEntriesCallback,
    StorageGetCallback, StorageKeysCallback, WebStorageKind, WebViewBackend, WebViewBounds,
    WebViewCallbacks, WebViewConfig, WebViewCookie, WebViewDataKinds, WebViewError,
    WebViewInstance, WebViewSource, clamp_zoom,
};
use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, extern_class,
    msg_send, sel,
};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSColor, NSEvent, NSMenu, NSResponder, NSView};
use objc2_foundation::{
    NSArray, NSError, NSJSONSerialization, NSJSONWritingOptions, NSKeyValueObservingOptions,
    NSMutableURLRequest, NSNumber, NSOperationQueue, NSPoint, NSRect, NSSize, NSString, NSURL,
    NSURLRequest, ns_string,
};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::{Rc, Weak};

#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {
    pub(super) static WKWebsiteDataTypeCookies: &'static NSString;
    pub(super) static WKWebsiteDataTypeDiskCache: &'static NSString;
    pub(super) static WKWebsiteDataTypeMemoryCache: &'static NSString;
    pub(super) static WKWebsiteDataTypeFetchCache: &'static NSString;
    pub(super) static WKWebsiteDataTypeLocalStorage: &'static NSString;
    pub(super) static WKWebsiteDataTypeSessionStorage: &'static NSString;
    pub(super) static WKWebsiteDataTypeIndexedDBDatabases: &'static NSString;
    pub(super) static WKWebsiteDataTypeServiceWorkerRegistrations: &'static NSString;
}

/// Unique address passed as KVO `context` so our observer only handles its own registrations.
pub(super) static KVO_CONTEXT: u8 = 0;

/// KVO properties observed on each mounted `WKWebView`.
const OBSERVED_KEY_PATHS: &[&str] = &[
    "title",
    "URL",
    "estimatedProgress",
    "loading",
    "canGoBack",
    "canGoForward",
];

/// `WKUserScriptInjectionTimeAtDocumentStart = 0`.
const WK_USER_SCRIPT_INJECTION_TIME_AT_DOCUMENT_START: isize = 0;
/// `WKAudiovisualMediaTypeNone = 0`.
const WK_AUDIOVISUAL_MEDIA_TYPE_NONE: usize = 0;
/// `WKAudiovisualMediaTypeAudio = 1 << 0`.
const WK_AUDIOVISUAL_MEDIA_TYPE_AUDIO: usize = 1;
/// `WKAudiovisualMediaTypeAll = usize::MAX`.
const WK_AUDIOVISUAL_MEDIA_TYPE_ALL: usize = usize::MAX;
/// `WKErrorJavaScriptResultTypeIsUnsupported = 5` (for example `undefined` or a function).
const WK_ERROR_JS_RESULT_TYPE_UNSUPPORTED: isize = 5;
/// macOS virtual key code for Escape (`kVK_Escape`).
const MACOS_KEYCODE_ESCAPE: u16 = 53;

/// JavaScript bridge injected at document start on macOS `WKWebView` so page scripts can exchange
/// messages with Rust via `window.elegance.postMessage(payload)` and `window.elegance.onMessage`.
const WKWEBVIEW_IPC_BRIDGE_SCRIPT: &str = r#"(function() {
  if (window.elegance && window.elegance.__installed) { return; }
  const listeners = [];
  window.elegance = {
    __installed: true,
    postMessage: function(payload) {
      const text = typeof payload === 'string' ? payload : JSON.stringify(payload);
      if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.elegance) {
        window.webkit.messageHandlers.elegance.postMessage(text);
      }
    },
    onMessage: function(callback) {
      if (typeof callback === 'function') {
        listeners.push(callback);
      }
    },
    __receive: function(payload) {
      for (let i = 0; i < listeners.length; i++) {
        try { listeners[i](payload); } catch (_) {}
      }
    }
  };
})();"#;

extern_class!(
    /// Objective-C runtime handle for `WebKit.WKWebView` so we can subclass it without an extra
    /// generated crate dependency.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WKWebView"]
    struct WkWebView;
);

define_class!(
    /// Flipped, clipping host `NSView` that frames a `WKWebView` at `visible_rect`.
    // SAFETY: `NSView` supports subclassing with `isFlipped` returning `YES`; no `Drop` needed.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ElgWebViewClipView"]
    struct ElgWebViewClipView;

    impl ElgWebViewClipView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> Bool {
            Bool::YES
        }
    }

    unsafe impl NSObjectProtocol for ElgWebViewClipView {}
);

impl ElgWebViewClipView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: standard `NSView.initWithFrame:` on the main thread.
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setWantsLayer(true);
        // Enable clipping on all macOS versions via `CALayer.masksToBounds` and (macOS 14+)
        // `NSView.clipsToBounds`.
        // SAFETY: querying `layer` and `clipsToBounds` on our newly created `NSView`.
        unsafe {
            let layer: Option<Retained<AnyObject>> = msg_send![&*view, layer];
            if let Some(layer) = layer {
                let _: () = msg_send![&*layer, setMasksToBounds: Bool::YES];
            }
            let has_clips: Bool = msg_send![&*view, respondsToSelector: sel!(setClipsToBounds:)];
            if has_clips.as_bool() {
                let _: () = msg_send![&*view, setClipsToBounds: Bool::YES];
            }
        }
        view.setHidden(true);
        view
    }
}

struct WebViewIvars {
    state: RefCell<Weak<MacOsState>>,
    context_menu: bool,
}

define_class!(
    /// `WKWebView` subclass bridging focus transitions, Escape key dismissal, and context menu
    /// suppression back to Elegance.
    // SAFETY: `WKWebView` is subclassable on the main thread; holds only a `Weak` to state.
    #[unsafe(super(WkWebView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ElgWKWebView"]
    #[ivars = WebViewIvars]
    struct ElgWKWebView;

    impl ElgWKWebView {
        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> Bool {
            // SAFETY: forwarding `becomeFirstResponder` to `WKWebView`.
            let accepted: Bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            if accepted.as_bool()
                && let Some(state) = self.ivars().state.borrow().upgrade()
                && !state.destroyed.get()
            {
                (state.callbacks.on_focus_change)(true);
            }
            accepted
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> Bool {
            // SAFETY: forwarding `resignFirstResponder` to `WKWebView`.
            let accepted: Bool = unsafe { msg_send![super(self), resignFirstResponder] };
            if accepted.as_bool()
                && let Some(state) = self.ivars().state.borrow().upgrade()
                && !state.destroyed.get()
            {
                (state.callbacks.on_focus_change)(false);
            }
            accepted
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if event.keyCode() == MACOS_KEYCODE_ESCAPE
                && let Some(state) = self.ivars().state.borrow().upgrade()
                && !state.destroyed.get()
            {
                (state.callbacks.on_escape_key)();
            }
            // SAFETY: forwarding key event to `WKWebView`.
            unsafe {
                let _: () = msg_send![super(self), keyDown: event];
            }
        }

        #[unsafe(method(menuForEvent:))]
        fn menu_for_event(&self, event: &NSEvent) -> *mut NSMenu {
            if !self.ivars().context_menu {
                return std::ptr::null_mut();
            }
            // SAFETY: forwarding `menuForEvent:` to `WKWebView`.
            unsafe { msg_send![super(self), menuForEvent: event] }
        }

        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            if !self.ivars().context_menu {
                menu.removeAllItems();
                return;
            }
            // SAFETY: forwarding `willOpenMenu:withEvent:` to `WKWebView`.
            unsafe {
                let _: () = msg_send![super(self), willOpenMenu: menu, withEvent: event];
            }
        }
    }

    unsafe impl NSObjectProtocol for ElgWKWebView {}
);

impl ElgWKWebView {
    fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        wk_config: &AnyObject,
        context_menu: bool,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(WebViewIvars {
            state: RefCell::new(Weak::new()),
            context_menu,
        });
        // SAFETY: designated initializer `-[WKWebView initWithFrame:configuration:]`.
        unsafe { msg_send![super(this), initWithFrame: frame, configuration: wk_config] }
    }
}

pub(super) struct MacOsState {
    pub(super) destroyed: Cell<bool>,
    parent_view: Retained<NSView>,
    clip_view: Retained<ElgWebViewClipView>,
    webview: Retained<ElgWKWebView>,
    pub(super) data_store: Retained<AnyObject>,
    user_content_controller: Retained<AnyObject>,
    delegate: Retained<ElgWebViewDelegate>,
    _scheme_handlers: Vec<Retained<ElgSchemeHandler>>,
    pub(super) callbacks: WebViewCallbacks,
    kvo_attached: Cell<bool>,
    pub(super) active_downloads: RefCell<Vec<Retained<AnyObject>>>,
    pub(super) pending_initial_source: RefCell<Option<WebViewSource>>,
    pub(super) pending_pre_nav_cookies: Cell<usize>,
    devtools_enabled: bool,
}

impl MacOsState {
    /// Starts the deferred initial navigation once pre-mount cookies have committed (if any).
    pub(super) fn maybe_start_initial_source(&self) {
        if self.destroyed.get() || self.pending_pre_nav_cookies.get() > 0 {
            return;
        }
        let Some(source) = self.pending_initial_source.borrow_mut().take() else {
            return;
        };
        match source {
            WebViewSource::Url(url) => self.load_url_live(&url),
            WebViewSource::Html { html, base_url } => {
                self.load_html_live(&html, base_url.as_deref());
            }
            WebViewSource::Blank => {}
        }
    }

    fn load_url_live(&self, url: &str) {
        let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(url)) else {
            return;
        };
        let request = NSURLRequest::requestWithURL(&ns_url);
        // SAFETY: loading `NSURLRequest` on live `WKWebView` on the main thread.
        unsafe {
            let _: Option<Retained<AnyObject>> = msg_send![&*self.webview, loadRequest: &*request];
        }
    }

    fn load_url_with_headers_live(&self, url: &str, headers: &[(String, String)]) {
        let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(url)) else {
            return;
        };
        let request = NSMutableURLRequest::requestWithURL(&ns_url);
        for (name, value) in headers {
            let clean_name = sanitize_header_fragment(name);
            let clean_value = sanitize_header_fragment(value);
            if !clean_name.is_empty() {
                request.setValue_forHTTPHeaderField(
                    Some(&NSString::from_str(&clean_value)),
                    &NSString::from_str(&clean_name),
                );
            }
        }
        // SAFETY: loading `NSMutableURLRequest` on live `WKWebView` on the main thread.
        unsafe {
            let _: Option<Retained<AnyObject>> = msg_send![&*self.webview, loadRequest: &*request];
        }
    }

    fn load_html_live(&self, html: &str, base_url: Option<&str>) {
        let ns_html = NSString::from_str(html);
        let ns_base = base_url.and_then(|u| NSURL::URLWithString(&NSString::from_str(u)));
        // SAFETY: calling `loadHTMLString:baseURL:` on live `WKWebView` on the main thread.
        unsafe {
            let _: Option<Retained<AnyObject>> =
                msg_send![&*self.webview, loadHTMLString: &*ns_html, baseURL: ns_base.as_deref()];
        }
    }

    fn apply_transparent(&self, transparent: bool) {
        let draws_bg = NSNumber::new_bool(!transparent);
        // SAFETY: KVC `drawsBackground` and `underPageBackgroundColor` on live `WKWebView`.
        unsafe {
            let _: () = msg_send![
                &*self.webview,
                setValue: &*draws_bg,
                forKey: ns_string!("drawsBackground")
            ];
            let has_under_page: Bool =
                msg_send![&*self.webview, respondsToSelector: sel!(setUnderPageBackgroundColor:)];
            if has_under_page.as_bool() {
                let color = if transparent {
                    NSColor::clearColor()
                } else {
                    NSColor::whiteColor()
                };
                let _: () = msg_send![&*self.webview, setUnderPageBackgroundColor: &*color];
            }
        }
    }

    fn blur_if_focused(&self) {
        let Some(window) = self.parent_view.window() else {
            return;
        };
        let Some(responder) = window.firstResponder() else {
            return;
        };

        // Only restore focus to the parent Elegance view if focus is currently inside our webview.
        // SAFETY: checking `isKindOfClass:` before downcasting `NSResponder` to `NSView`.
        let is_view: Bool = unsafe { msg_send![&*responder, isKindOfClass: NSView::class()] };
        if is_view.as_bool() {
            // SAFETY: checked `isKindOfClass: NSView` above.
            let view: &NSView = unsafe { &*(Retained::as_ptr(&responder).cast::<NSView>()) };
            if view.isDescendantOf(&self.webview) {
                let _ = window.makeFirstResponder(Some(&self.parent_view));
            }
        }
    }

    fn apply_bounds(&self, bounds: WebViewBounds) {
        let show = bounds.visible
            && !bounds.visible_rect.is_empty()
            && bounds.visible_rect.x.is_finite()
            && bounds.visible_rect.y.is_finite()
            && bounds.visible_rect.width.is_finite()
            && bounds.visible_rect.height.is_finite()
            && bounds.drawn_frame.x.is_finite()
            && bounds.drawn_frame.y.is_finite()
            && bounds.drawn_frame.width.is_finite()
            && bounds.drawn_frame.height.is_finite();

        if !show {
            self.blur_if_focused();
            self.clip_view.setHidden(true);
            return;
        }

        let vx = f64::from(bounds.visible_rect.x);
        let vy = f64::from(bounds.visible_rect.y);
        let vw = f64::from(bounds.visible_rect.width.max(0.0));
        let vh = f64::from(bounds.visible_rect.height.max(0.0));

        let parent_bounds = self.parent_view.bounds();
        let clip_y = if self.parent_view.isFlipped() {
            vy
        } else {
            parent_bounds.size.height - vy - vh
        };

        self.clip_view
            .setFrame(NSRect::new(NSPoint::new(vx, clip_y), NSSize::new(vw, vh)));

        let dx = f64::from(bounds.drawn_frame.x) - vx;
        let dy = f64::from(bounds.drawn_frame.y) - vy;
        let dw = f64::from(bounds.drawn_frame.width.max(0.0));
        let dh = f64::from(bounds.drawn_frame.height.max(0.0));

        self.webview
            .setFrame(NSRect::new(NSPoint::new(dx, dy), NSSize::new(dw, dh)));
        self.clip_view.setHidden(false);
    }

    fn eval_js_json(
        self: &Rc<Self>,
        script: &str,
        on_result: impl FnOnce(Result<String, WebViewError>) + 'static,
    ) {
        if self.destroyed.get() {
            on_result(Err(WebViewError::Detached));
            return;
        }

        let ns_script = NSString::from_str(script);
        let weak_state = Rc::downgrade(self);
        let cb_cell = RefCell::new(Some(on_result));

        let block = RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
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

            if !error.is_null() {
                // SAFETY: WebKit passes a valid `NSError` pointer when evaluation fails.
                let err = unsafe { &*error };
                if err.domain().to_string() == "WKErrorDomain"
                    && err.code() == WK_ERROR_JS_RESULT_TYPE_UNSUPPORTED
                {
                    cb(Ok("null".to_owned()));
                } else {
                    cb(Err(WebViewError::ScriptFailed(
                        err.localizedDescription().to_string(),
                    )));
                }
                return;
            }

            cb(objc_result_to_json(result));
        });

        // SAFETY: `evaluateJavaScript:completionHandler:` runs on the main thread.
        unsafe {
            let _: () = msg_send![
                &*self.webview,
                evaluateJavaScript: &*ns_script,
                completionHandler: &*block
            ];
        }
    }
}

/// Serializes an Objective-C value returned by `-[WKWebView evaluateJavaScript:completionHandler:]`
/// into an RFC 8259 JSON string matching WebView2's `ExecuteScript` contract.
fn objc_result_to_json(result: *mut AnyObject) -> Result<String, WebViewError> {
    if result.is_null() {
        return Ok("null".to_owned());
    }

    // SAFETY: `result` is a non-null Objective-C object returned by WebKit on the main thread.
    let obj = unsafe { &*result };
    if let Some(null_class) = AnyClass::get(c"NSNull") {
        // SAFETY: `isKindOfClass:` on valid ObjC object.
        let is_null: Bool = unsafe { msg_send![obj, isKindOfClass: null_class] };
        if is_null.as_bool() {
            return Ok("null".to_owned());
        }
    }

    // Wrap the value in a 1-element `NSArray` so `NSJSONSerialization` handles top-level
    // primitives (`NSNumber` booleans/numbers, `NSString`) identically across all macOS versions.
    let array = NSArray::from_slice(&[obj]);
    // SAFETY: `isValidJSONObject:` and `dataWithJSONObject:options:error:` on a valid `NSArray`.
    let valid = unsafe { NSJSONSerialization::isValidJSONObject(&array) };
    if !valid {
        return Ok("null".to_owned());
    }

    let data = unsafe {
        NSJSONSerialization::dataWithJSONObject_options_error(&array, NSJSONWritingOptions::empty())
    }
    .map_err(|err| WebViewError::ScriptFailed(err.localizedDescription().to_string()))?;

    let bytes = data.to_vec();
    let json = std::str::from_utf8(&bytes).map_err(|e| {
        WebViewError::ScriptFailed(format!("invalid UTF-8 from JSON serializer: {e}"))
    })?;

    let trimmed = json.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
        Ok(trimmed[1..trimmed.len() - 1].to_owned())
    } else {
        Ok(trimmed.to_owned())
    }
}

pub(super) fn sanitize_header_fragment(value: &str) -> String {
    value
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}

/// Adds a document-start `WKUserScript` to `user_content_controller`.
fn add_user_script(ucc: &AnyObject, source: &str) -> Result<(), WebViewError> {
    let script_class = AnyClass::get(c"WKUserScript").ok_or_else(|| {
        WebViewError::Unavailable("WebKit WKUserScript class is unavailable".to_owned())
    })?;
    let ns_source = NSString::from_str(source);

    // SAFETY: allocating and initializing `WKUserScript`, then adding it to `WKUserContentController`.
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![script_class, alloc];
        let script: Option<Retained<AnyObject>> = msg_send![
            alloc,
            initWithSource: &*ns_source,
            injectionTime: WK_USER_SCRIPT_INJECTION_TIME_AT_DOCUMENT_START,
            forMainFrameOnly: Bool::YES
        ];
        if let Some(script) = script {
            let _: () = msg_send![ucc, addUserScript: &*script];
        }
    }

    Ok(())
}

/// macOS `WKWebView` backend bound to one parent Elegance `NSView`.
pub(crate) struct MacOsWebViewBackend {
    parent_view: Retained<NSView>,
}

impl MacOsWebViewBackend {
    pub(crate) fn new(parent_view: Retained<NSView>) -> Self {
        Self { parent_view }
    }
}

impl WebViewBackend for MacOsWebViewBackend {
    fn create(
        &self,
        config: WebViewConfig,
        callbacks: WebViewCallbacks,
    ) -> Result<Box<dyn WebViewInstance>, WebViewError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            WebViewError::Platform("WKWebView must be created on the main thread".to_owned())
        })?;

        let config_class = AnyClass::get(c"WKWebViewConfiguration").ok_or_else(|| {
            WebViewError::Unavailable(
                "WebKit WKWebViewConfiguration class is unavailable".to_owned(),
            )
        })?;
        let ucc_class = AnyClass::get(c"WKUserContentController").ok_or_else(|| {
            WebViewError::Unavailable(
                "WebKit WKUserContentController class is unavailable".to_owned(),
            )
        })?;
        let wk_class = AnyClass::get(c"WKWebView").ok_or_else(|| {
            WebViewError::Unavailable("WebKit WKWebView class is unavailable".to_owned())
        })?;

        // Fail fast if any custom protocol scheme is already handled natively by WebKit so
        // `setURLSchemeHandler:forURLScheme:` never throws an Objective-C exception.
        for (scheme, _) in &config.custom_protocols {
            let ns_scheme = NSString::from_str(scheme);
            // SAFETY: `+[WKWebView handlesURLScheme:]` checks built-in scheme support.
            let handled: Bool = unsafe { msg_send![wk_class, handlesURLScheme: &*ns_scheme] };
            if handled.as_bool() {
                return Err(WebViewError::InvalidScheme(format!(
                    "scheme `{scheme}` is reserved by WebKit"
                )));
            }
        }

        let data_store = cookies::data_store_for_profile(&config.profile)?;
        let delegate = ElgWebViewDelegate::new(mtm);

        // SAFETY: constructing `WKWebViewConfiguration` and `WKUserContentController` on main thread.
        let (wk_config, ucc): (Retained<AnyObject>, Retained<AnyObject>) = unsafe {
            let wk_config: Retained<AnyObject> = msg_send![config_class, new];
            let ucc: Retained<AnyObject> = msg_send![ucc_class, new];
            let _: () = msg_send![&*wk_config, setWebsiteDataStore: &*data_store];
            let _: () = msg_send![&*wk_config, setUserContentController: &*ucc];

            let media_types = match config.autoplay {
                AutoplayPolicy::Allow => WK_AUDIOVISUAL_MEDIA_TYPE_NONE,
                AutoplayPolicy::AllowMuted => WK_AUDIOVISUAL_MEDIA_TYPE_AUDIO,
                AutoplayPolicy::UserGestureRequired | AutoplayPolicy::Deny => {
                    WK_AUDIOVISUAL_MEDIA_TYPE_ALL
                }
            };
            let _: () =
                msg_send![&*wk_config, setMediaTypesRequiringUserActionForPlayback: media_types];

            if config.devtools {
                let prefs: Option<Retained<AnyObject>> = msg_send![&*wk_config, preferences];
                if let Some(prefs) = prefs {
                    let yes = NSNumber::new_bool(true);
                    let _: () = msg_send![
                        &*prefs,
                        setValue: &*yes,
                        forKey: ns_string!("developerExtrasEnabled")
                    ];
                }
            }

            let _: () =
                msg_send![&*ucc, addScriptMessageHandler: &*delegate, name: ns_string!("elegance")];
            (wk_config, ucc)
        };

        add_user_script(&ucc, WKWEBVIEW_IPC_BRIDGE_SCRIPT)?;
        for script in &config.init_scripts {
            add_user_script(&ucc, script)?;
        }

        let mut scheme_handlers = Vec::with_capacity(config.custom_protocols.len());
        for (scheme, handler) in config.custom_protocols {
            let scheme_handler = ElgSchemeHandler::new(mtm, handler);
            let ns_scheme = NSString::from_str(&scheme);
            // SAFETY: scheme was checked against `handlesURLScheme:` above.
            unsafe {
                let _: () = msg_send![
                    &*wk_config,
                    setURLSchemeHandler: &*scheme_handler,
                    forURLScheme: &*ns_scheme
                ];
            }
            scheme_handlers.push(scheme_handler);
        }

        let zero_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        let clip_view = ElgWebViewClipView::new(mtm, zero_rect);
        // Keep the container pinned to the top edge of an unflipped `NSView` during vertical
        // window resizes even when `drawn_frame` itself does not change.
        if !self.parent_view.isFlipped() {
            clip_view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
        }

        let webview = ElgWKWebView::new(mtm, zero_rect, &wk_config, config.context_menu);

        // SAFETY: configuring `WKWebView` properties and delegates on the main thread.
        unsafe {
            if let Some(ua) = &config.user_agent {
                let ns_ua = NSString::from_str(ua);
                let _: () = msg_send![&*webview, setCustomUserAgent: &*ns_ua];
            }

            let has_inspectable: Bool =
                msg_send![&*webview, respondsToSelector: sel!(setInspectable:)];
            if has_inspectable.as_bool() {
                let _: () = msg_send![&*webview, setInspectable: Bool::new(config.devtools)];
            }

            let _: () = msg_send![&*webview, setNavigationDelegate: &*delegate];
            let _: () = msg_send![&*webview, setUIDelegate: &*delegate];
        }

        clip_view.addSubview(&webview);
        self.parent_view.addSubview(&clip_view);

        let initial_source = match config.initial_source {
            WebViewSource::Blank => None,
            other => Some(other),
        };

        let state = Rc::new(MacOsState {
            destroyed: Cell::new(false),
            parent_view: self.parent_view.clone(),
            clip_view,
            webview,
            data_store,
            user_content_controller: ucc,
            delegate,
            _scheme_handlers: scheme_handlers,
            callbacks,
            kvo_attached: Cell::new(false),
            active_downloads: RefCell::new(Vec::new()),
            pending_initial_source: RefCell::new(initial_source),
            pending_pre_nav_cookies: Cell::new(0),
            devtools_enabled: config.devtools,
        });

        // Wire weak back-references now that `MacOsState` is in its `Rc`.
        *state.webview.ivars().state.borrow_mut() = Rc::downgrade(&state);
        *state.delegate.ivars().state.borrow_mut() = Rc::downgrade(&state);
        for handler in &state._scheme_handlers {
            *handler.ivars().state.borrow_mut() = Rc::downgrade(&state);
        }

        state.apply_transparent(config.transparent);

        // Register KVO observers for live title, URL, progress, loading, and history updates.
        // SAFETY: `state.delegate` implements `observeValueForKeyPath:ofObject:change:context:`
        // and every registered key path is removed in `destroy()`.
        unsafe {
            let ctx = &raw const KVO_CONTEXT as *mut c_void;
            for &path in OBSERVED_KEY_PATHS {
                let ns_path = NSString::from_str(path);
                let _: () = msg_send![
                    &*state.webview,
                    addObserver: &*state.delegate,
                    forKeyPath: &*ns_path,
                    options: NSKeyValueObservingOptions::New,
                    context: ctx
                ];
            }
        }
        state.kvo_attached.set(true);

        // Defer initial navigation to the next main-queue turn so `WebViewHandle::attach` can
        // flush pre-seeded cookies immediately after `create()` returns.
        if state.pending_initial_source.borrow().is_some() {
            let weak_state = Rc::downgrade(&state);
            let block = RcBlock::new(move || {
                if let Some(state) = weak_state.upgrade() {
                    state.maybe_start_initial_source();
                }
            });
            let queue = NSOperationQueue::mainQueue();
            // SAFETY: scheduling a main-queue block on the main thread.
            unsafe {
                queue.addOperationWithBlock(&block);
            }
        }

        Ok(Box::new(MacOsWebViewInstance { state }))
    }
}

struct MacOsWebViewInstance {
    state: Rc<MacOsState>,
}

impl WebViewInstance for MacOsWebViewInstance {
    fn set_bounds(&self, bounds: WebViewBounds) {
        if !self.state.destroyed.get() {
            self.state.apply_bounds(bounds);
        }
    }

    fn set_transparent(&self, transparent: bool) {
        if !self.state.destroyed.get() {
            self.state.apply_transparent(transparent);
        }
    }

    fn load_url(&self, url: &str) {
        if self.state.destroyed.get() {
            return;
        }
        self.state.pending_initial_source.borrow_mut().take();
        self.state.load_url_live(url);
    }

    fn load_url_with_headers(&self, url: &str, headers: &[(String, String)]) {
        if self.state.destroyed.get() {
            return;
        }
        self.state.pending_initial_source.borrow_mut().take();
        self.state.load_url_with_headers_live(url, headers);
    }

    fn load_html(&self, html: &str, base_url: Option<&str>) {
        if self.state.destroyed.get() {
            return;
        }
        self.state.pending_initial_source.borrow_mut().take();
        self.state.load_html_live(html, base_url);
    }

    fn go_back(&self) {
        if self.state.destroyed.get() {
            return;
        }
        // SAFETY: `goBack` on live `WKWebView` on the main thread.
        unsafe {
            let _: Option<Retained<AnyObject>> = msg_send![&*self.state.webview, goBack];
        }
    }

    fn go_forward(&self) {
        if self.state.destroyed.get() {
            return;
        }
        // SAFETY: `goForward` on live `WKWebView` on the main thread.
        unsafe {
            let _: Option<Retained<AnyObject>> = msg_send![&*self.state.webview, goForward];
        }
    }

    fn reload(&self) {
        if self.state.destroyed.get() {
            return;
        }
        // SAFETY: `reload` on live `WKWebView` on the main thread.
        unsafe {
            let _: Option<Retained<AnyObject>> = msg_send![&*self.state.webview, reload];
        }
    }

    fn stop(&self) {
        if self.state.destroyed.get() {
            return;
        }
        // SAFETY: `stopLoading` on live `WKWebView` on the main thread.
        unsafe {
            let _: () = msg_send![&*self.state.webview, stopLoading];
        }
    }

    fn eval_js(&self, script: &str) {
        if self.state.destroyed.get() {
            return;
        }
        let ns_script = NSString::from_str(script);
        let nil_block: *const AnyObject = std::ptr::null();
        // SAFETY: `evaluateJavaScript:completionHandler:` accepts a nullable completion handler.
        unsafe {
            let _: () = msg_send![
                &*self.state.webview,
                evaluateJavaScript: &*ns_script,
                completionHandler: nil_block
            ];
        }
    }

    fn eval_js_result(&self, script: &str, on_result: EvalResultCallback) {
        self.state.eval_js_json(script, on_result);
    }

    fn post_message(&self, payload: &str) {
        if self.state.destroyed.get() {
            return;
        }
        let encoded = encode_json_string(payload);
        let script = format!(
            "if (window.elegance && window.elegance.__receive) {{ window.elegance.__receive({encoded}); }}"
        );
        self.eval_js(&script);
    }

    fn set_zoom(&self, factor: f64) {
        if self.state.destroyed.get() {
            return;
        }
        let clamped = clamp_zoom(factor);
        // SAFETY: `setPageZoom:` (`CGFloat`) on live `WKWebView` (macOS 11+).
        unsafe {
            let has_zoom: Bool =
                msg_send![&*self.state.webview, respondsToSelector: sel!(setPageZoom:)];
            if has_zoom.as_bool() {
                let _: () = msg_send![&*self.state.webview, setPageZoom: clamped];
            }
        }
    }

    fn open_devtools(&self) {
        if self.state.destroyed.get() || !self.state.devtools_enabled {
            return;
        }
        // SAFETY: guarded with `respondsToSelector:` so future WebKit changes degrade cleanly.
        unsafe {
            let has_inspector: Bool =
                msg_send![&*self.state.webview, respondsToSelector: sel!(_inspector)];
            if has_inspector.as_bool() {
                let inspector: Option<Retained<AnyObject>> =
                    msg_send![&*self.state.webview, _inspector];
                if let Some(inspector) = inspector {
                    let can_show: Bool = msg_send![&*inspector, respondsToSelector: sel!(show)];
                    if can_show.as_bool() {
                        let _: () = msg_send![&*inspector, show];
                    }
                }
            }
        }
    }

    fn clear_data(&self, kinds: WebViewDataKinds) {
        if !self.state.destroyed.get() {
            cookies::clear_data(&self.state, kinds);
        }
    }

    fn get_cookies(&self, url: Option<&str>, on_result: CookiesCallback) {
        if self.state.destroyed.get() {
            on_result(Err(WebViewError::Detached));
            return;
        }
        cookies::get_cookies(&self.state, url, on_result);
    }

    fn set_cookie(&self, cookie: &WebViewCookie) {
        if !self.state.destroyed.get() {
            cookies::set_cookie(&self.state, cookie);
        }
    }

    fn delete_cookie(&self, name: &str, domain: &str, path: &str) {
        if !self.state.destroyed.get() {
            cookies::delete_cookie(&self.state, name, domain, path);
        }
    }

    fn clear_cookies(&self) {
        if !self.state.destroyed.get() {
            cookies::clear_cookies(&self.state);
        }
    }

    fn storage_get(&self, kind: WebStorageKind, key: &str, on_result: StorageGetCallback) {
        let script = storage_get_script(kind, key);
        self.state.eval_js_json(&script, move |res| {
            on_result(res.and_then(|json| parse_json_optional_string(&json)));
        });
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
        self.state.eval_js_json(&script, move |res| {
            on_result(res.and_then(|json| parse_json_string_array(&json)));
        });
    }

    fn storage_entries(&self, kind: WebStorageKind, on_result: StorageEntriesCallback) {
        let script = storage_entries_script(kind);
        self.state.eval_js_json(&script, move |res| {
            on_result(res.and_then(|json| parse_json_string_pairs(&json)));
        });
    }

    fn storage_clear(&self, kind: WebStorageKind) {
        let script = storage_clear_script(kind);
        self.eval_js(&script);
    }

    fn focus(&self) {
        if self.state.destroyed.get() {
            return;
        }
        if let Some(window) = self.state.parent_view.window() {
            let _ = window.makeFirstResponder(Some(&self.state.webview));
        }
    }

    fn blur(&self) {
        if !self.state.destroyed.get() {
            self.state.blur_if_focused();
        }
    }

    fn destroy(&self) {
        if self.state.destroyed.replace(true) {
            return;
        }

        self.state.pending_initial_source.borrow_mut().take();

        if self.state.kvo_attached.replace(false) {
            let ctx = &raw const KVO_CONTEXT as *mut c_void;
            // SAFETY: removing the exact KVO observations registered in `create()`.
            unsafe {
                for &path in OBSERVED_KEY_PATHS {
                    let ns_path = NSString::from_str(path);
                    let _: () = msg_send![
                        &*self.state.webview,
                        removeObserver: &*self.state.delegate,
                        forKeyPath: &*ns_path,
                        context: ctx
                    ];
                }
            }
        }

        // SAFETY: detaching delegates, script message handlers, and downloads before removing views.
        unsafe {
            let nil_obj: *const AnyObject = std::ptr::null();
            let _: () = msg_send![&*self.state.webview, setNavigationDelegate: nil_obj];
            let _: () = msg_send![&*self.state.webview, setUIDelegate: nil_obj];
            let _: () = msg_send![&*self.state.webview, stopLoading];
            let _: () = msg_send![
                &*self.state.user_content_controller,
                removeScriptMessageHandlerForName: ns_string!("elegance")
            ];
            let _: () = msg_send![&*self.state.user_content_controller, removeAllUserScripts];

            let downloads: Vec<Retained<AnyObject>> =
                self.state.active_downloads.borrow_mut().drain(..).collect();
            for dl in downloads {
                let _: () = msg_send![&*dl, setDelegate: nil_obj];
                let _: () = msg_send![&*dl, cancel: nil_obj];
            }
        }

        self.state.blur_if_focused();
        self.state.webview.removeFromSuperview();
        self.state.clip_view.removeFromSuperview();
    }
}

impl Drop for MacOsWebViewInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objc_result_to_json_serializes_null_booleans_numbers_strings_and_arrays() {
        assert_eq!(objc_result_to_json(std::ptr::null_mut()).unwrap(), "null");

        let yes = NSNumber::new_bool(true);
        assert_eq!(
            objc_result_to_json(Retained::as_ptr(&yes) as *mut AnyObject).unwrap(),
            "true"
        );

        let no = NSNumber::new_bool(false);
        assert_eq!(
            objc_result_to_json(Retained::as_ptr(&no) as *mut AnyObject).unwrap(),
            "false"
        );

        let num = NSNumber::new_i32(42);
        assert_eq!(
            objc_result_to_json(Retained::as_ptr(&num) as *mut AnyObject).unwrap(),
            "42"
        );

        let text = NSString::from_str("hello \"world\"\nline2");
        assert_eq!(
            objc_result_to_json(Retained::as_ptr(&text) as *mut AnyObject).unwrap(),
            r#""hello \"world\"\nline2""#
        );

        let a = NSString::from_str("k1");
        let b = NSString::from_str("k2");
        let arr = NSArray::from_slice(&[&*a, &*b]);
        assert_eq!(
            objc_result_to_json(Retained::as_ptr(&arr) as *mut AnyObject).unwrap(),
            r#"["k1","k2"]"#
        );
    }
}
