//! Linux embedded webview backend using GTK3 + WebKit2GTK 4.1 (`libwebkit2gtk-4.1.so.0`).
//!
//! Each mounted webview creates a borderless, undecorated `GtkWindow` reparented as an X11 child
//! window of the parent Elegance window (`XReparentWindow`) and hosts a `WebKitWebView` inside a
//! `GtkFixed` container. Sizing the X11 child window to `visible_rect` and positioning the
//! `WebKitWebView` at `drawn_frame - visible_rect` provides smooth clipped scrolling without page
//! reflow.
//!
//! Because winit drives its own Linux event loop, [`pump_events`] drains pending GLib/GTK main
//! context iterations on each platform turn while [`has_live_webviews`] reports whether any
//! WebKitGTK view is currently mounted.

mod cookies;
mod ffi;
mod signals;

use self::cookies::ProfileContext;
use self::ffi::{
    GError, GTK_WINDOW_TOPLEVEL, GdkRGBA, WEBKIT_AUTOPLAY_ALLOW,
    WEBKIT_AUTOPLAY_ALLOW_WITHOUT_SOUND, WEBKIT_AUTOPLAY_DENY,
    WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START,
    WebKitGtkApi, X11_CURRENT_TIME, X11_REVERT_TO_PARENT, as_gssize, c_str_to_string, take_gerror,
    to_cstring,
};
use self::signals::SignalHandle;
use crate::webview::json::{
    encode_json_string, parse_json_optional_string, parse_json_string_array,
    parse_json_string_pairs, storage_clear_script, storage_entries_script, storage_get_script,
    storage_keys_script, storage_remove_script, storage_set_script,
};
use crate::webview::{
    AutoplayPolicy, CookiesCallback, EvalResultCallback, StorageEntriesCallback,
    StorageGetCallback, StorageKeysCallback, WebStorageKind, WebViewBackend, WebViewBounds,
    WebViewCallbacks, WebViewConfig, WebViewCookie, WebViewDataKinds, WebViewError,
    WebViewInstance, WebViewSource, clamp_zoom, validate_custom_scheme,
};
use elg_core::{AppCode, run_app_code};
use std::cell::{Cell, RefCell};
use std::ffi::{c_int, c_uint, c_ulong, c_void};
use std::ptr;
use std::rc::{Rc, Weak};

/// Maximum GLib main-context iterations drained per Elegance event-loop turn.
const MAX_GLIB_ITERATIONS_PER_TURN: usize = 64;

/// JavaScript bridge injected at document start on Linux WebKitGTK so page scripts can exchange
/// messages with Rust via `window.elegance.postMessage(payload)` and `window.elegance.onMessage`.
const WEBKITGTK_IPC_BRIDGE_SCRIPT: &str = r#"(function() {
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

thread_local! {
    /// Count of currently mounted (not yet destroyed) Linux WebKitGTK views on the UI thread.
    static LIVE_WEBVIEWS: Cell<usize> = const { Cell::new(0) };
}

/// Whether at least one Linux WebKitGTK view is currently mounted on this thread.
pub(crate) fn has_live_webviews() -> bool {
    LIVE_WEBVIEWS.with(|c| c.get() > 0)
}

/// Pumps pending GLib/GTK main-context events without blocking.
///
/// Returns `true` if more events remain pending after [`MAX_GLIB_ITERATIONS_PER_TURN`] iterations.
pub(crate) fn pump_events() -> bool {
    let Some(api) = WebKitGtkApi::loaded() else {
        return false;
    };

    for _ in 0..MAX_GLIB_ITERATIONS_PER_TURN {
        // SAFETY: non-blocking GLib default main-context iteration on the main thread.
        if unsafe { (api.g_main_context_iteration)(ptr::null_mut(), 0) } == 0 {
            return false;
        }
    }

    // SAFETY: checking if additional GLib events are queued on the main thread.
    unsafe { (api.g_main_context_pending)(ptr::null_mut()) != 0 }
}

pub(super) struct LinuxState {
    pub(super) api: &'static WebKitGtkApi,
    pub(super) destroyed: Cell<bool>,
    pub(super) parent_xid: u32,
    pub(super) host_window: *mut c_void,
    pub(super) fixed: *mut c_void,
    pub(super) webview: *mut c_void,
    pub(super) user_content_manager: *mut c_void,
    pub(super) profile: ProfileContext,
    pub(super) callbacks: WebViewCallbacks,
    pub(super) signals: RefCell<Vec<SignalHandle>>,
    pub(super) pending_initial_source: RefCell<Option<WebViewSource>>,
    pub(super) pending_pre_nav_cookies: Cell<usize>,
    pub(super) last_load_failed: Cell<bool>,
    pub(super) focused: Cell<bool>,
    pub(super) reparented: Cell<bool>,
    pub(super) child_xid: Cell<c_ulong>,
    pub(super) xdisplay: Cell<*mut c_void>,
    pub(super) context_menu: bool,
    pub(super) devtools_enabled: bool,
}

impl LinuxState {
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

    pub(super) fn load_url_live(&self, url: &str) {
        if self.destroyed.get() {
            return;
        }
        let c_url = to_cstring(url);
        // SAFETY: loading URI on live `WebKitWebView` on the main thread.
        unsafe { (self.api.webkit_web_view_load_uri)(self.webview, c_url.as_ptr()) };
    }

    fn load_url_with_headers_live(&self, url: &str, headers: &[(String, String)]) {
        if self.destroyed.get() {
            return;
        }
        let api = self.api;
        let c_url = to_cstring(url);
        // SAFETY: creating `WebKitURIRequest`, appending headers, loading it, and releasing ref.
        unsafe {
            let req = (api.webkit_uri_request_new)(c_url.as_ptr());
            if req.is_null() {
                return;
            }
            let soup_hdrs = (api.webkit_uri_request_get_http_headers)(req);
            if !soup_hdrs.is_null() {
                for (name, value) in headers {
                    let clean_name = signals::sanitize_header_fragment(name);
                    let clean_value = signals::sanitize_header_fragment(value);
                    if !clean_name.is_empty() {
                        let c_k = to_cstring(&clean_name);
                        let c_v = to_cstring(&clean_value);
                        (api.soup_message_headers_append)(soup_hdrs, c_k.as_ptr(), c_v.as_ptr());
                    }
                }
            }
            (api.webkit_web_view_load_request)(self.webview, req);
            (api.g_object_unref)(req);
        }
    }

    fn load_html_live(&self, html: &str, base_url: Option<&str>) {
        if self.destroyed.get() {
            return;
        }
        let c_html = to_cstring(html);
        let c_base = base_url.map(to_cstring);
        let base_ptr = c_base.as_ref().map_or(ptr::null(), |s| s.as_ptr());
        // SAFETY: calling `webkit_web_view_load_html` on live `WebKitWebView` on the main thread.
        unsafe {
            (self.api.webkit_web_view_load_html)(self.webview, c_html.as_ptr(), base_ptr);
        }
    }

    fn apply_transparent(&self, transparent: bool) {
        if self.destroyed.get() {
            return;
        }
        let rgba = if transparent {
            GdkRGBA {
                red: 0.0,
                green: 0.0,
                blue: 0.0,
                alpha: 0.0,
            }
        } else {
            GdkRGBA {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
                alpha: 1.0,
            }
        };
        // SAFETY: `webkit_web_view_set_background_color` copies `*const GdkRGBA`.
        unsafe { (self.api.webkit_web_view_set_background_color)(self.webview, &rgba) };
    }

    fn ensure_reparented(&self, x: c_int, y: c_int) -> bool {
        if self.reparented.get() {
            return true;
        }
        let api = self.api;
        // SAFETY: realizing the borderless `GtkWindow` to obtain its X11 window ID and reparenting
        // it directly into the parent Elegance X11 window using GTK's own X11 display connection.
        unsafe {
            (api.gtk_widget_realize)(self.host_window);
            let gdk_win = (api.gtk_widget_get_window)(self.host_window);
            let gdk_display = (api.gtk_widget_get_display)(self.host_window);
            if gdk_win.is_null() || gdk_display.is_null() {
                return false;
            }
            let child_xid = (api.gdk_x11_window_get_xid)(gdk_win);
            let xdisplay = (api.gdk_x11_display_get_xdisplay)(gdk_display);
            if child_xid == 0 || xdisplay.is_null() {
                return false;
            }
            (api.x_reparent_window)(xdisplay, child_xid, c_ulong::from(self.parent_xid), x, y);
            (api.x_sync)(xdisplay, 0);
            self.child_xid.set(child_xid);
            self.xdisplay.set(xdisplay);
            self.reparented.set(true);
            true
        }
    }

    fn apply_bounds(&self, bounds: WebViewBounds) {
        if self.destroyed.get() {
            return;
        }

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

        let api = self.api;
        if !show {
            self.blur_if_focused();
            // SAFETY: hiding our host `GtkWindow` on the main thread.
            unsafe { (api.gtk_widget_hide)(self.host_window) };
            return;
        }

        let scale = if bounds.scale.is_finite() && bounds.scale > 0.0 {
            bounds.scale
        } else {
            1.0
        };

        let vis_x = (bounds.visible_rect.x * scale).round() as c_int;
        let vis_y = (bounds.visible_rect.y * scale).round() as c_int;
        let vis_w = (bounds.visible_rect.width * scale).round().max(1.0) as c_int;
        let vis_h = (bounds.visible_rect.height * scale).round().max(1.0) as c_int;

        if !self.ensure_reparented(vis_x, vis_y) {
            return;
        }

        // SAFETY: synchronizing GTK widget geometry inside `GtkFixed` and X11 child window bounds.
        unsafe {
            let gdk_win = (api.gtk_widget_get_window)(self.host_window);
            let gtk_scale = if gdk_win.is_null() {
                1.0_f32
            } else {
                (api.gdk_window_get_scale_factor)(gdk_win).max(1) as f32
            };

            let gtk_w = (vis_w as f32 / gtk_scale).round().max(1.0) as c_int;
            let gtk_h = (vis_h as f32 / gtk_scale).round().max(1.0) as c_int;
            let web_w = (bounds.drawn_frame.width * scale / gtk_scale)
                .round()
                .max(1.0) as c_int;
            let web_h = (bounds.drawn_frame.height * scale / gtk_scale)
                .round()
                .max(1.0) as c_int;
            let off_x = ((bounds.drawn_frame.x - bounds.visible_rect.x) * scale / gtk_scale).round()
                as c_int;
            let off_y = ((bounds.drawn_frame.y - bounds.visible_rect.y) * scale / gtk_scale).round()
                as c_int;

            (api.gtk_widget_set_size_request)(self.webview, web_w, web_h);
            (api.gtk_fixed_move)(self.fixed, self.webview, off_x, off_y);
            (api.gtk_window_resize)(self.host_window, gtk_w, gtk_h);
            (api.gtk_widget_show_all)(self.host_window);

            let xdisplay = self.xdisplay.get();
            let child_xid = self.child_xid.get();
            if !xdisplay.is_null() && child_xid != 0 {
                (api.x_move_resize_window)(
                    xdisplay,
                    child_xid,
                    vis_x,
                    vis_y,
                    vis_w as c_uint,
                    vis_h as c_uint,
                );
                (api.x_sync)(xdisplay, 0);
            }
        }
    }

    fn blur_if_focused(&self) {
        if !self.focused.get() {
            return;
        }
        let xdisplay = self.xdisplay.get();
        if !xdisplay.is_null() && self.parent_xid != 0 {
            // SAFETY: returning X11 input focus to the parent Elegance window.
            unsafe {
                (self.api.x_set_input_focus)(
                    xdisplay,
                    c_ulong::from(self.parent_xid),
                    X11_REVERT_TO_PARENT,
                    X11_CURRENT_TIME,
                );
                (self.api.x_sync)(xdisplay, 0);
            }
        }
        self.focused.set(false);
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

        let api = self.api;
        if let (Some(eval_fn), Some(_)) = (
            api.webkit_web_view_evaluate_javascript,
            api.webkit_web_view_evaluate_javascript_finish,
        ) {
            let ctx = Box::into_raw(Box::new(EvalJsCtx {
                api,
                state: Rc::downgrade(self),
                on_result: Box::new(on_result),
                uses_new_api: true,
            }));
            // SAFETY: WebKit copies `script` of explicit byte `length` synchronously.
            unsafe {
                eval_fn(
                    self.webview,
                    script.as_ptr().cast(),
                    as_gssize(script.len()),
                    ptr::null(),
                    ptr::null(),
                    ptr::null_mut(),
                    Some(on_eval_js_done),
                    ctx.cast(),
                );
            }
            return;
        }

        if let (Some(run_fn), Some(_)) = (
            api.webkit_web_view_run_javascript,
            api.webkit_web_view_run_javascript_finish,
        ) {
            let c_script = to_cstring(script);
            let ctx = Box::into_raw(Box::new(EvalJsCtx {
                api,
                state: Rc::downgrade(self),
                on_result: Box::new(on_result),
                uses_new_api: false,
            }));
            // SAFETY: legacy WebKitGTK 2.36/2.38 JS evaluation on the main thread.
            unsafe {
                run_fn(
                    self.webview,
                    c_script.as_ptr(),
                    ptr::null_mut(),
                    Some(on_eval_js_done),
                    ctx.cast(),
                );
            }
            return;
        }

        on_result(Err(WebViewError::Unsupported(
            "WebKitGTK JavaScript evaluation API is unavailable".to_owned(),
        )));
    }

    fn eval_js_fire_and_forget(&self, script: &str) {
        if self.destroyed.get() {
            return;
        }
        let api = self.api;
        if let Some(eval_fn) = api.webkit_web_view_evaluate_javascript {
            // SAFETY: fire-and-forget JS evaluation on live `WebKitWebView`.
            unsafe {
                eval_fn(
                    self.webview,
                    script.as_ptr().cast(),
                    as_gssize(script.len()),
                    ptr::null(),
                    ptr::null(),
                    ptr::null_mut(),
                    None,
                    ptr::null_mut(),
                );
            }
        } else if let Some(run_fn) = api.webkit_web_view_run_javascript {
            let c_script = to_cstring(script);
            // SAFETY: legacy fire-and-forget JS evaluation on live `WebKitWebView`.
            unsafe {
                run_fn(
                    self.webview,
                    c_script.as_ptr(),
                    ptr::null_mut(),
                    None,
                    ptr::null_mut(),
                );
            }
        }
    }
}

struct EvalJsCtx {
    api: &'static WebKitGtkApi,
    state: Weak<LinuxState>,
    on_result: EvalResultCallback,
    uses_new_api: bool,
}

unsafe extern "C" fn on_eval_js_done(
    source: *mut c_void,
    res: *mut c_void,
    user_data: *mut c_void,
) {
    // SAFETY: `user_data` was allocated via `Box::into_raw` for this one-shot callback.
    let ctx = unsafe { Box::from_raw(user_data.cast::<EvalJsCtx>()) };
    let api = ctx.api;

    let mut error: *mut GError = ptr::null_mut();
    let result: Result<String, WebViewError> = if ctx.uses_new_api {
        // SAFETY: finishing `webkit_web_view_evaluate_javascript` returns a newly referenced `JSCValue*`.
        unsafe {
            let Some(finish) = api.webkit_web_view_evaluate_javascript_finish else {
                run_app_code(AppCode::EventHandler, || {
                    (ctx.on_result)(Err(WebViewError::Unsupported(
                        "evaluate_javascript_finish missing".to_owned(),
                    )));
                });
                return;
            };
            let jsc_val = finish(source, res, &mut error);
            let converted = if !error.is_null() {
                Err(WebViewError::ScriptFailed(take_gerror(api, error)))
            } else {
                jsc_value_to_json(api, jsc_val)
            };
            if !jsc_val.is_null() {
                (api.g_object_unref)(jsc_val);
            }
            converted
        }
    } else {
        // SAFETY: finishing `webkit_web_view_run_javascript` returns a `WebKitJavascriptResult*`.
        unsafe {
            let Some(finish) = api.webkit_web_view_run_javascript_finish else {
                run_app_code(AppCode::EventHandler, || {
                    (ctx.on_result)(Err(WebViewError::Unsupported(
                        "run_javascript_finish missing".to_owned(),
                    )));
                });
                return;
            };
            let js_res = finish(source, res, &mut error);
            let converted = if !error.is_null() {
                Err(WebViewError::ScriptFailed(take_gerror(api, error)))
            } else if js_res.is_null() {
                Ok("null".to_owned())
            } else {
                let jsc_val = (api.webkit_javascript_result_get_js_value)(js_res);
                jsc_value_to_json(api, jsc_val)
            };
            if !js_res.is_null() {
                (api.webkit_javascript_result_unref)(js_res);
            }
            converted
        }
    };

    if ctx.state.upgrade().is_none_or(|s| s.destroyed.get()) {
        run_app_code(AppCode::EventHandler, || {
            (ctx.on_result)(Err(WebViewError::Detached));
        });
        return;
    }

    run_app_code(AppCode::EventHandler, || {
        (ctx.on_result)(result);
    });
}

unsafe fn jsc_value_to_json(
    api: &WebKitGtkApi,
    jsc_val: *mut c_void,
) -> Result<String, WebViewError> {
    if jsc_val.is_null() {
        return Ok("null".to_owned());
    }
    // SAFETY: `jsc_val` is a valid non-null `JSCValue*` on the main thread.
    unsafe {
        if (api.jsc_value_is_undefined)(jsc_val) != 0 || (api.jsc_value_is_null)(jsc_val) != 0 {
            return Ok("null".to_owned());
        }
        let raw = (api.jsc_value_to_json)(jsc_val, 0);
        if raw.is_null() {
            return Ok("null".to_owned());
        }
        let text = c_str_to_string(raw);
        (api.g_free)(raw.cast());
        Ok(text)
    }
}

fn add_user_script(api: &WebKitGtkApi, ucm: *mut c_void, source: &str) {
    let c_source = to_cstring(source);
    // SAFETY: creating a document-start top-frame `WebKitUserScript`, adding it, and unreffing it.
    unsafe {
        let script = (api.webkit_user_script_new)(
            c_source.as_ptr(),
            WEBKIT_USER_CONTENT_INJECT_TOP_FRAME,
            WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START,
            ptr::null(),
            ptr::null(),
        );
        if !script.is_null() {
            (api.webkit_user_content_manager_add_script)(ucm, script);
            (api.webkit_user_script_unref)(script);
        }
    }
}

/// Linux WebKitGTK backend bound to one parent Elegance X11 window (or `None` on native Wayland).
pub(crate) struct LinuxWebViewBackend {
    parent_xid: Option<u32>,
}

impl LinuxWebViewBackend {
    pub(crate) fn new(parent_xid: Option<u32>) -> Self {
        Self { parent_xid }
    }
}

impl WebViewBackend for LinuxWebViewBackend {
    fn create(
        &self,
        config: WebViewConfig,
        callbacks: WebViewCallbacks,
    ) -> Result<Box<dyn WebViewInstance>, WebViewError> {
        let Some(parent_xid) = self.parent_xid else {
            return Err(WebViewError::Unavailable(
                "Linux WebView currently requires an X11 window (set WINIT_UNIX_BACKEND=x11 on Wayland)"
                    .to_owned(),
            ));
        };

        let api = WebKitGtkApi::load()?;

        // Fail fast if any custom protocol scheme is malformed or reserved.
        let mut validated_protocols = Vec::with_capacity(config.custom_protocols.len());
        for (scheme, handler) in config.custom_protocols {
            let normalized = validate_custom_scheme(&scheme)?;
            validated_protocols.push((normalized, handler));
        }

        let profile = cookies::context_for_profile(api, &config.profile)?;

        // SAFETY: constructing GTK3 container hierarchy and `WebKitWebView` on the main thread.
        let (host_window, fixed, webview, ucm) = unsafe {
            let ucm = (api.webkit_user_content_manager_new)();
            if ucm.is_null() {
                cookies::release_profile(api, &profile);
                return Err(WebViewError::Platform(
                    "failed to create WebKitUserContentManager".to_owned(),
                ));
            }

            let settings = (api.webkit_settings_new)();
            if settings.is_null() {
                (api.g_object_unref)(ucm);
                cookies::release_profile(api, &profile);
                return Err(WebViewError::Platform(
                    "failed to create WebKitSettings".to_owned(),
                ));
            }
            (api.webkit_settings_set_enable_developer_extras)(
                settings,
                c_int::from(config.devtools),
            );
            if let Some(ua) = &config.user_agent {
                let c_ua = to_cstring(ua);
                (api.webkit_settings_set_user_agent)(settings, c_ua.as_ptr());
            }

            let policies = if let Some(new_policies) = api.webkit_website_policies_new_with_policies
            {
                let autoplay = match config.autoplay {
                    AutoplayPolicy::Allow => WEBKIT_AUTOPLAY_ALLOW,
                    AutoplayPolicy::AllowMuted | AutoplayPolicy::UserGestureRequired => {
                        WEBKIT_AUTOPLAY_ALLOW_WITHOUT_SOUND
                    }
                    AutoplayPolicy::Deny => WEBKIT_AUTOPLAY_DENY,
                };
                new_policies(c"autoplay".as_ptr(), autoplay, ptr::null::<c_void>())
            } else {
                ptr::null_mut()
            };

            let wv_type = (api.webkit_web_view_get_type)();
            let webview = if !policies.is_null() {
                (api.g_object_new)(
                    wv_type,
                    c"web-context".as_ptr(),
                    profile.web_context,
                    c"user-content-manager".as_ptr(),
                    ucm,
                    c"settings".as_ptr(),
                    settings,
                    c"website-policies".as_ptr(),
                    policies,
                    ptr::null::<c_void>(),
                )
            } else {
                (api.g_object_new)(
                    wv_type,
                    c"web-context".as_ptr(),
                    profile.web_context,
                    c"user-content-manager".as_ptr(),
                    ucm,
                    c"settings".as_ptr(),
                    settings,
                    ptr::null::<c_void>(),
                )
            };

            // `WebKitWebView` retains references to `settings` and `policies`.
            (api.g_object_unref)(settings);
            if !policies.is_null() {
                (api.g_object_unref)(policies);
            }

            if webview.is_null() {
                (api.g_object_unref)(ucm);
                cookies::release_profile(api, &profile);
                return Err(WebViewError::Unavailable(
                    "failed to create WebKitWebView".to_owned(),
                ));
            }

            // Install the IPC bridge and user init scripts before registering the host container.
            let _ = (api.webkit_user_content_manager_register_script_message_handler)(
                ucm,
                c"elegance".as_ptr(),
            );
            add_user_script(api, ucm, WEBKITGTK_IPC_BRIDGE_SCRIPT);
            for script in &config.init_scripts {
                add_user_script(api, ucm, script);
            }

            let host_window = (api.gtk_window_new)(GTK_WINDOW_TOPLEVEL);
            if host_window.is_null() {
                (api.g_object_ref_sink)(webview);
                (api.g_object_unref)(webview);
                (api.g_object_unref)(ucm);
                cookies::release_profile(api, &profile);
                return Err(WebViewError::Platform(
                    "failed to create GTK host window".to_owned(),
                ));
            }
            (api.gtk_window_set_decorated)(host_window, 0);
            (api.gtk_window_set_skip_taskbar_hint)(host_window, 1);
            (api.gtk_window_set_skip_pager_hint)(host_window, 1);
            (api.gtk_window_set_accept_focus)(host_window, 1);
            (api.gtk_widget_set_app_paintable)(host_window, 1);

            let screen = (api.gtk_widget_get_screen)(host_window);
            if !screen.is_null() {
                let visual = (api.gdk_screen_get_rgba_visual)(screen);
                if !visual.is_null() {
                    (api.gtk_widget_set_visual)(host_window, visual);
                }
            }

            let fixed = (api.gtk_fixed_new)();
            if fixed.is_null() {
                (api.gtk_widget_destroy)(host_window);
                (api.g_object_ref_sink)(webview);
                (api.g_object_unref)(webview);
                (api.g_object_unref)(ucm);
                cookies::release_profile(api, &profile);
                return Err(WebViewError::Platform(
                    "failed to create GtkFixed container".to_owned(),
                ));
            }
            (api.gtk_container_add)(host_window, fixed);
            (api.gtk_fixed_put)(fixed, webview, 0, 0);

            (host_window, fixed, webview, ucm)
        };

        if !validated_protocols.is_empty() {
            signals::register_custom_protocols(
                api,
                profile.web_context,
                webview,
                &validated_protocols,
            );
        }

        let initial_source = match config.initial_source {
            WebViewSource::Blank => None,
            other => Some(other),
        };
        let state = Rc::new(LinuxState {
            api,
            destroyed: Cell::new(false),
            parent_xid,
            host_window,
            fixed,
            webview,
            user_content_manager: ucm,
            profile,
            callbacks,
            signals: RefCell::new(Vec::new()),
            pending_initial_source: RefCell::new(initial_source),
            pending_pre_nav_cookies: Cell::new(0),
            last_load_failed: Cell::new(false),
            focused: Cell::new(false),
            reparented: Cell::new(false),
            child_xid: Cell::new(0),
            xdisplay: Cell::new(ptr::null_mut()),
            context_menu: config.context_menu,
            devtools_enabled: config.devtools,
        });

        signals::connect_all(&state);
        state.apply_transparent(config.transparent);

        LIVE_WEBVIEWS.with(|c| c.set(c.get().saturating_add(1)));

        // Defer initial navigation to the next GLib idle turn so pre-mount commands (such as
        // `set_cookie`) run immediately after `create()` returns, in both `App::run()` and
        // `WinitPlatform`-only harnesses.
        if state.pending_initial_source.borrow().is_some() {
            let weak_init = Box::into_raw(Box::new(Rc::downgrade(&state)));
            // SAFETY: scheduling a one-shot GLib idle source on the default main context.
            let source_id = unsafe { (api.g_idle_add)(on_deferred_initial_load, weak_init.cast()) };
            if source_id == 0 {
                // SAFETY: GLib did not take ownership when `g_idle_add` failed.
                unsafe { drop(Box::from_raw(weak_init)) };
                state.maybe_start_initial_source();
            }
        }

        Ok(Box::new(LinuxWebViewInstance { state }))
    }
}

unsafe extern "C" fn on_deferred_initial_load(user_data: *mut c_void) -> c_int {
    if !user_data.is_null() {
        // SAFETY: `user_data` was allocated via `Box::into_raw` for this one-shot idle source.
        let weak = unsafe { Box::from_raw(user_data.cast::<Weak<LinuxState>>()) };
        if let Some(state) = weak.upgrade() {
            state.maybe_start_initial_source();
        }
    }
    // `G_SOURCE_REMOVE` (0): run once.
    0
}

struct LinuxWebViewInstance {
    state: Rc<LinuxState>,
}

impl LinuxWebViewInstance {
    fn teardown(&self) {
        if self.state.destroyed.replace(true) {
            return;
        }

        LIVE_WEBVIEWS.with(|c| c.set(c.get().saturating_sub(1)));

        let api = self.state.api;
        self.state.blur_if_focused();
        signals::disconnect_all(&self.state);
        signals::unregister_custom_protocols(
            self.state.profile.web_context,
            self.state.webview,
            self.state.profile.ephemeral,
        );

        // SAFETY: cleaning up WebKitGTK/GTK3 widgets and GObject refs on the main thread.
        unsafe {
            (api.webkit_web_view_stop_loading)(self.state.webview);
            (api.webkit_user_content_manager_unregister_script_message_handler)(
                self.state.user_content_manager,
                c"elegance".as_ptr(),
            );
            (api.gtk_widget_destroy)(self.state.host_window);
            (api.g_object_unref)(self.state.user_content_manager);
        }

        cookies::release_profile(api, &self.state.profile);
    }
}

impl Drop for LinuxWebViewInstance {
    fn drop(&mut self) {
        self.teardown();
    }
}

impl WebViewInstance for LinuxWebViewInstance {
    fn set_bounds(&self, bounds: WebViewBounds) {
        self.state.apply_bounds(bounds);
    }

    fn set_transparent(&self, transparent: bool) {
        self.state.apply_transparent(transparent);
    }

    fn load_url(&self, url: &str) {
        self.state.pending_initial_source.borrow_mut().take();
        self.state.load_url_live(url);
    }

    fn load_url_with_headers(&self, url: &str, headers: &[(String, String)]) {
        self.state.pending_initial_source.borrow_mut().take();
        self.state.load_url_with_headers_live(url, headers);
    }

    fn load_html(&self, html: &str, base_url: Option<&str>) {
        self.state.pending_initial_source.borrow_mut().take();
        self.state.load_html_live(html, base_url);
    }

    fn go_back(&self) {
        if !self.state.destroyed.get() {
            // SAFETY: navigating backward on live `WebKitWebView`.
            unsafe { (self.state.api.webkit_web_view_go_back)(self.state.webview) };
        }
    }

    fn go_forward(&self) {
        if !self.state.destroyed.get() {
            // SAFETY: navigating forward on live `WebKitWebView`.
            unsafe { (self.state.api.webkit_web_view_go_forward)(self.state.webview) };
        }
    }

    fn reload(&self) {
        if !self.state.destroyed.get() {
            // SAFETY: reloading live `WebKitWebView`.
            unsafe { (self.state.api.webkit_web_view_reload)(self.state.webview) };
        }
    }

    fn stop(&self) {
        if !self.state.destroyed.get() {
            // SAFETY: stopping load on live `WebKitWebView`.
            unsafe { (self.state.api.webkit_web_view_stop_loading)(self.state.webview) };
        }
    }

    fn eval_js(&self, script: &str) {
        self.state.eval_js_fire_and_forget(script);
    }

    fn eval_js_result(&self, script: &str, on_result: EvalResultCallback) {
        self.state.eval_js_json(script, on_result);
    }

    fn post_message(&self, payload: &str) {
        let encoded = encode_json_string(payload);
        let script = format!("window.elegance && window.elegance.__receive({encoded});");
        self.state.eval_js_fire_and_forget(&script);
    }

    fn set_zoom(&self, factor: f64) {
        if !self.state.destroyed.get() {
            let clamped = clamp_zoom(factor);
            // SAFETY: setting zoom level on live `WebKitWebView`.
            unsafe { (self.state.api.webkit_web_view_set_zoom_level)(self.state.webview, clamped) };
        }
    }

    fn open_devtools(&self) {
        if self.state.destroyed.get() || !self.state.devtools_enabled {
            return;
        }
        let api = self.state.api;
        // SAFETY: opening WebKitGTK inspector when developer extras were enabled.
        unsafe {
            let inspector = (api.webkit_web_view_get_inspector)(self.state.webview);
            if !inspector.is_null() {
                (api.webkit_web_inspector_show)(inspector);
            }
        }
    }

    fn clear_data(&self, kinds: WebViewDataKinds) {
        cookies::clear_data(&self.state, kinds);
    }

    fn get_cookies(&self, url: Option<&str>, on_result: CookiesCallback) {
        cookies::get_cookies(&self.state, url, on_result);
    }

    fn set_cookie(&self, cookie: &WebViewCookie) {
        cookies::set_cookie(&self.state, cookie);
    }

    fn delete_cookie(&self, name: &str, domain: &str, path: &str) {
        cookies::delete_cookie(&self.state, name, domain, path);
    }

    fn clear_cookies(&self) {
        cookies::clear_data(&self.state, WebViewDataKinds::COOKIES);
    }

    fn storage_get(&self, kind: WebStorageKind, key: &str, on_result: StorageGetCallback) {
        let script = storage_get_script(kind, key);
        self.state.eval_js_json(&script, move |res| {
            let parsed = res.and_then(|json| parse_json_optional_string(&json));
            on_result(parsed);
        });
    }

    fn storage_set(&self, kind: WebStorageKind, key: &str, value: &str) {
        let script = storage_set_script(kind, key, value);
        self.state.eval_js_fire_and_forget(&script);
    }

    fn storage_remove(&self, kind: WebStorageKind, key: &str) {
        let script = storage_remove_script(kind, key);
        self.state.eval_js_fire_and_forget(&script);
    }

    fn storage_keys(&self, kind: WebStorageKind, on_result: StorageKeysCallback) {
        let script = storage_keys_script(kind);
        self.state.eval_js_json(&script, move |res| {
            let parsed = res.and_then(|json| parse_json_string_array(&json));
            on_result(parsed);
        });
    }

    fn storage_entries(&self, kind: WebStorageKind, on_result: StorageEntriesCallback) {
        let script = storage_entries_script(kind);
        self.state.eval_js_json(&script, move |res| {
            let parsed = res.and_then(|json| parse_json_string_pairs(&json));
            on_result(parsed);
        });
    }

    fn storage_clear(&self, kind: WebStorageKind) {
        let script = storage_clear_script(kind);
        self.state.eval_js_fire_and_forget(&script);
    }

    fn focus(&self) {
        if self.state.destroyed.get() {
            return;
        }
        let api = self.state.api;
        // SAFETY: focusing the embedded X11 child window and `WebKitWebView` widget.
        unsafe {
            let xdisplay = self.state.xdisplay.get();
            let child_xid = self.state.child_xid.get();
            if !xdisplay.is_null() && child_xid != 0 {
                (api.x_set_input_focus)(
                    xdisplay,
                    child_xid,
                    X11_REVERT_TO_PARENT,
                    X11_CURRENT_TIME,
                );
                (api.x_sync)(xdisplay, 0);
            }
            (api.gtk_widget_grab_focus)(self.state.webview);
        }
    }

    fn blur(&self) {
        self.state.blur_if_focused();
    }

    fn destroy(&self) {
        self.teardown();
    }
}
