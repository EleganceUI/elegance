//! GObject signal handlers and custom URI scheme dispatch for the Linux WebKitGTK backend.

use super::LinuxState;
use super::ffi::{
    GDK_KEY_ESCAPE, GError, GdkEventKey, SOUP_MESSAGE_HEADERS_RESPONSE, WEBKIT_LOAD_COMMITTED,
    WEBKIT_LOAD_FINISHED, WEBKIT_LOAD_STARTED, WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION,
    WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION, WEBKIT_POLICY_DECISION_TYPE_RESPONSE,
    WebKitGtkApi, as_gssize, c_str_to_string, take_gerror, to_cstring,
};
use crate::webview::{
    CustomProtocolHandler, DownloadDecision, DownloadRequest, MAX_CUSTOM_PROTOCOL_RESPONSE_BYTES,
    MAX_IPC_BYTES, NavigationDecision, NavigationDecisionRequest, NewWindowDecision,
    NewWindowRequest, WebViewError, WebViewLoadEvent, WebViewRequest, validate_url,
};
use elg_core::{AppCode, run_app_code};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::ptr;
use std::rc::{Rc, Weak};

/// Tracks a connected signal `(gobject, handler_id)` so `destroy()` disconnects cleanly.
pub(super) struct SignalHandle {
    pub(super) object: *mut c_void,
    pub(super) handler_id: c_ulong,
}

/// Destroy notify freeing a `Box<Weak<LinuxState>>` passed as signal `user_data`.
unsafe extern "C" fn drop_weak_state(data: *mut c_void, _closure: *mut c_void) {
    if !data.is_null() {
        // SAFETY: `data` was allocated by `Box::into_raw(Box::new(Weak<LinuxState>))`.
        unsafe { drop(Box::from_raw(data.cast::<Weak<LinuxState>>())) };
    }
}

/// Connects a GObject signal with a `Weak<LinuxState>` user_data freed automatically on disconnect.
unsafe fn connect_weak(
    api: &WebKitGtkApi,
    object: *mut c_void,
    signal: &CStr,
    callback: *const c_void,
    state: &Rc<LinuxState>,
) -> SignalHandle {
    let data = Box::into_raw(Box::new(Rc::downgrade(state)));
    // SAFETY: `object` is a live GObject, `callback` matches the signal's C signature, and
    // `drop_weak_state` frees `data` when the signal disconnects or `object` is finalized.
    let handler_id = unsafe {
        (api.g_signal_connect_data)(
            object,
            signal.as_ptr(),
            callback,
            data.cast(),
            Some(drop_weak_state),
            0,
        )
    };
    SignalHandle { object, handler_id }
}

fn upgrade_live(user_data: *mut c_void) -> Option<Rc<LinuxState>> {
    if user_data.is_null() {
        return None;
    }
    // SAFETY: `user_data` points to a live `Weak<LinuxState>` managed by `drop_weak_state`.
    let weak = unsafe { &*(user_data.cast::<Weak<LinuxState>>()) };
    weak.upgrade().filter(|s| !s.destroyed.get())
}

fn run_app_returning<T>(f: impl FnOnce() -> T) -> Option<T> {
    let mut out = None;
    run_app_code(AppCode::EventHandler, || {
        out = Some(f());
    });
    out
}

/// Connects all WebKitWebView, WebKitUserContentManager, WebKitWebContext, and GtkWidget signals.
pub(super) fn connect_all(state: &Rc<LinuxState>) {
    let api = state.api;
    let wv = state.webview;
    let ucm = state.user_content_manager;
    let ctx = state.profile.web_context;

    // SAFETY: all GObjects are live on the main thread and every callback signature matches GTK3 /
    // WebKit2GTK 4.1 signal definitions.
    let handles = unsafe {
        vec![
            connect_weak(
                api,
                wv,
                c"load-changed",
                on_load_changed as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"load-failed",
                on_load_failed as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"notify::title",
                on_notify_title as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"notify::uri",
                on_notify_uri as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"notify::estimated-load-progress",
                on_notify_progress as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"notify::is-loading",
                on_notify_is_loading as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"decide-policy",
                on_decide_policy as *const c_void,
                state,
            ),
            connect_weak(api, wv, c"create", on_create as *const c_void, state),
            connect_weak(
                api,
                wv,
                c"context-menu",
                on_context_menu as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"focus-in-event",
                on_focus_in as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"focus-out-event",
                on_focus_out as *const c_void,
                state,
            ),
            connect_weak(
                api,
                wv,
                c"key-press-event",
                on_key_press as *const c_void,
                state,
            ),
            connect_weak(
                api,
                ucm,
                c"script-message-received::elegance",
                on_script_message as *const c_void,
                state,
            ),
            connect_weak(
                api,
                ctx,
                c"download-started",
                on_download_started as *const c_void,
                state,
            ),
        ]
    };

    *state.signals.borrow_mut() = handles;
}

/// Disconnects all registered signals on `state`.
pub(super) fn disconnect_all(state: &LinuxState) {
    let api = state.api;
    let handles: Vec<SignalHandle> = state.signals.borrow_mut().drain(..).collect();
    for handle in handles {
        if !handle.object.is_null() && handle.handler_id != 0 {
            // SAFETY: `object` is still alive during `destroy()` before `gtk_widget_destroy`.
            unsafe { (api.g_signal_handler_disconnect)(handle.object, handle.handler_id) };
        }
    }
}

fn sync_history(state: &LinuxState) {
    let api = state.api;
    // SAFETY: querying `WebKitWebView` navigation state on the main thread.
    let (back, forward) = unsafe {
        (
            (api.webkit_web_view_can_go_back)(state.webview) != 0,
            (api.webkit_web_view_can_go_forward)(state.webview) != 0,
        )
    };
    run_app_code(AppCode::EventHandler, || {
        (state.callbacks.on_history_change)(back, forward);
    });
}

unsafe extern "C" fn on_load_changed(
    webview: *mut c_void,
    load_event: c_int,
    user_data: *mut c_void,
) {
    let Some(state) = upgrade_live(user_data) else {
        return;
    };
    let api = state.api;
    // SAFETY: `webkit_web_view_get_uri` returns a borrowed C string on the main thread.
    let url = unsafe { c_str_to_string((api.webkit_web_view_get_uri)(webview)) };

    match load_event {
        WEBKIT_LOAD_STARTED => {
            state.last_load_failed.set(false);
            run_app_code(AppCode::EventHandler, || {
                (state.callbacks.on_loading_change)(true);
                if !url.is_empty() {
                    (state.callbacks.on_url_change)(url.clone());
                }
                (state.callbacks.on_load_state)(WebViewLoadEvent::Started { url });
            });
        }
        WEBKIT_LOAD_COMMITTED => {
            run_app_code(AppCode::EventHandler, || {
                if !url.is_empty() {
                    (state.callbacks.on_url_change)(url.clone());
                }
                (state.callbacks.on_load_state)(WebViewLoadEvent::Committed { url });
            });
            sync_history(&state);
        }
        WEBKIT_LOAD_FINISHED => {
            let failed = state.last_load_failed.replace(false);
            // SAFETY: querying `title` on a live `WebKitWebView` on the main thread.
            let title = unsafe { c_str_to_string((api.webkit_web_view_get_title)(webview)) };
            run_app_code(AppCode::EventHandler, || {
                (state.callbacks.on_loading_change)(false);
                (state.callbacks.on_progress_change)(1.0);
                if !url.is_empty() {
                    (state.callbacks.on_url_change)(url.clone());
                }
                if !title.is_empty() {
                    (state.callbacks.on_title_change)(title);
                }
                if !failed {
                    (state.callbacks.on_load_state)(WebViewLoadEvent::Finished { url });
                }
            });
            sync_history(&state);
        }
        _ => {
            if !url.is_empty() {
                run_app_code(AppCode::EventHandler, || {
                    (state.callbacks.on_url_change)(url);
                });
            }
        }
    }
}

unsafe extern "C" fn on_load_failed(
    _webview: *mut c_void,
    _load_event: c_int,
    failing_uri: *const c_char,
    error: *mut GError,
    user_data: *mut c_void,
) -> c_int {
    let Some(state) = upgrade_live(user_data) else {
        return 0;
    };
    state.last_load_failed.set(true);
    // SAFETY: `failing_uri` and `error` are borrowed pointers from WebKitGTK's signal emission.
    let url = unsafe { c_str_to_string(failing_uri) };
    let message = if error.is_null() {
        "navigation failed".to_owned()
    } else {
        // SAFETY: `error` is a valid `GError` owned by WebKitGTK (do not free here).
        unsafe { c_str_to_string((*error).message) }
    };

    run_app_code(AppCode::EventHandler, || {
        (state.callbacks.on_loading_change)(false);
        (state.callbacks.on_load_state)(WebViewLoadEvent::Failed {
            url,
            error: message,
        });
    });
    0
}

unsafe extern "C" fn on_notify_title(
    webview: *mut c_void,
    _pspec: *mut c_void,
    user_data: *mut c_void,
) {
    let Some(state) = upgrade_live(user_data) else {
        return;
    };
    // SAFETY: querying `title` on a live `WebKitWebView` on the main thread.
    let title = unsafe { c_str_to_string((state.api.webkit_web_view_get_title)(webview)) };
    run_app_code(AppCode::EventHandler, || {
        (state.callbacks.on_title_change)(title);
    });
}

unsafe extern "C" fn on_notify_uri(
    webview: *mut c_void,
    _pspec: *mut c_void,
    user_data: *mut c_void,
) {
    let Some(state) = upgrade_live(user_data) else {
        return;
    };
    // SAFETY: querying `uri` on a live `WebKitWebView` on the main thread.
    let url = unsafe { c_str_to_string((state.api.webkit_web_view_get_uri)(webview)) };
    if !url.is_empty() {
        run_app_code(AppCode::EventHandler, || {
            (state.callbacks.on_url_change)(url);
        });
    }
    sync_history(&state);
}

unsafe extern "C" fn on_notify_progress(
    webview: *mut c_void,
    _pspec: *mut c_void,
    user_data: *mut c_void,
) {
    let Some(state) = upgrade_live(user_data) else {
        return;
    };
    // SAFETY: querying `estimated-load-progress` on a live `WebKitWebView`.
    let progress = unsafe { (state.api.webkit_web_view_get_estimated_load_progress)(webview) };
    run_app_code(AppCode::EventHandler, || {
        (state.callbacks.on_progress_change)(progress as f32);
    });
}

unsafe extern "C" fn on_notify_is_loading(
    webview: *mut c_void,
    _pspec: *mut c_void,
    user_data: *mut c_void,
) {
    let Some(state) = upgrade_live(user_data) else {
        return;
    };
    // SAFETY: querying `is-loading` on a live `WebKitWebView`.
    let loading = unsafe { (state.api.webkit_web_view_is_loading)(webview) != 0 };
    run_app_code(AppCode::EventHandler, || {
        (state.callbacks.on_loading_change)(loading);
    });
    sync_history(&state);
}

unsafe extern "C" fn on_decide_policy(
    _webview: *mut c_void,
    decision: *mut c_void,
    decision_type: c_int,
    user_data: *mut c_void,
) -> c_int {
    let Some(state) = upgrade_live(user_data) else {
        return 0;
    };
    let api = state.api;

    match decision_type {
        WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION => {
            // SAFETY: `decision` is a `WebKitNavigationPolicyDecision*` for this decision type.
            let (url, is_user_initiated, is_main_frame) = unsafe {
                let action =
                    (api.webkit_navigation_policy_decision_get_navigation_action)(decision);
                let req = if action.is_null() {
                    ptr::null_mut()
                } else {
                    (api.webkit_navigation_action_get_request)(action)
                };
                let url = if req.is_null() {
                    String::new()
                } else {
                    c_str_to_string((api.webkit_uri_request_get_uri)(req))
                };
                let user = !action.is_null()
                    && (api.webkit_navigation_action_is_user_gesture)(action) != 0;
                let frame_name = if !action.is_null()
                    && let Some(get_frame) = api.webkit_navigation_action_get_frame_name
                {
                    c_str_to_string(get_frame(action))
                } else {
                    String::new()
                };
                let main_frame =
                    frame_name.is_empty() || frame_name == "_top" || frame_name == "_self";
                (url, user, main_frame)
            };

            let nav_req = NavigationDecisionRequest {
                url,
                is_main_frame,
                is_user_initiated,
            };
            let result = run_app_returning(|| (state.callbacks.on_navigate)(&nav_req))
                .unwrap_or(NavigationDecision::Cancel);

            match result {
                NavigationDecision::Allow => {
                    // SAFETY: accepting navigation policy decision.
                    unsafe { (api.webkit_policy_decision_use)(decision) };
                }
                // `OpenExternal` was already dispatched by the view layer callback wrapper.
                NavigationDecision::Cancel | NavigationDecision::OpenExternal => {
                    // SAFETY: rejecting navigation policy decision.
                    unsafe { (api.webkit_policy_decision_ignore)(decision) };
                }
            }
            1
        }
        WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION => {
            // SAFETY: `decision` is a `WebKitNavigationPolicyDecision*` for new-window actions.
            let (url, is_user_initiated) = unsafe {
                let action =
                    (api.webkit_navigation_policy_decision_get_navigation_action)(decision);
                let req = if action.is_null() {
                    ptr::null_mut()
                } else {
                    (api.webkit_navigation_action_get_request)(action)
                };
                let url = if req.is_null() {
                    String::new()
                } else {
                    c_str_to_string((api.webkit_uri_request_get_uri)(req))
                };
                let user = !action.is_null()
                    && (api.webkit_navigation_action_is_user_gesture)(action) != 0;
                (url, user)
            };

            // SAFETY: always ignore popup creation here; `OpenInCurrent` loads in this view and
            // `OpenExternal` is dispatched by the view layer callback wrapper.
            unsafe { (api.webkit_policy_decision_ignore)(decision) };

            let new_req = NewWindowRequest {
                url: url.clone(),
                is_user_initiated,
            };
            let answer = run_app_returning(|| (state.callbacks.on_new_window)(&new_req))
                .unwrap_or(NewWindowDecision::Cancel);

            if answer == NewWindowDecision::OpenInCurrent && validate_url(&url).is_ok() {
                state.load_url_live(&url);
            }
            1
        }
        WEBKIT_POLICY_DECISION_TYPE_RESPONSE => {
            // SAFETY: `decision` is a `WebKitResponsePolicyDecision*` for response decisions.
            let supported =
                unsafe { (api.webkit_response_policy_decision_is_mime_type_supported)(decision) };
            if supported == 0 {
                // SAFETY: turn unsupported MIME responses into downloads so `on_download` decides.
                unsafe { (api.webkit_policy_decision_download)(decision) };
                1
            } else {
                0
            }
        }
        _ => 0,
    }
}

unsafe extern "C" fn on_create(
    _webview: *mut c_void,
    action: *mut c_void,
    user_data: *mut c_void,
) -> *mut c_void {
    let Some(state) = upgrade_live(user_data) else {
        return ptr::null_mut();
    };
    let api = state.api;

    // SAFETY: `action` is a valid `WebKitNavigationAction*` from WebKit's `create` signal.
    let (url, is_user_initiated) = unsafe {
        let req = if action.is_null() {
            ptr::null_mut()
        } else {
            (api.webkit_navigation_action_get_request)(action)
        };
        let url = if req.is_null() {
            String::new()
        } else {
            c_str_to_string((api.webkit_uri_request_get_uri)(req))
        };
        let user = !action.is_null() && (api.webkit_navigation_action_is_user_gesture)(action) != 0;
        (url, user)
    };

    let req = NewWindowRequest {
        url: url.clone(),
        is_user_initiated,
    };
    let decision = run_app_returning(|| (state.callbacks.on_new_window)(&req))
        .unwrap_or(NewWindowDecision::Cancel);

    if decision == NewWindowDecision::OpenInCurrent && validate_url(&url).is_ok() {
        state.load_url_live(&url);
    }

    ptr::null_mut()
}

unsafe extern "C" fn on_context_menu(
    _webview: *mut c_void,
    _menu: *mut c_void,
    _event: *mut c_void,
    _hit_test: *mut c_void,
    user_data: *mut c_void,
) -> c_int {
    let Some(state) = upgrade_live(user_data) else {
        return 0;
    };
    // Return TRUE (1) to suppress the native context menu when disabled.
    c_int::from(!state.context_menu)
}

unsafe extern "C" fn on_focus_in(
    _widget: *mut c_void,
    _event: *mut c_void,
    user_data: *mut c_void,
) -> c_int {
    if let Some(state) = upgrade_live(user_data) {
        state.focused.set(true);
        run_app_code(AppCode::EventHandler, || {
            (state.callbacks.on_focus_change)(true);
        });
    }
    0
}

unsafe extern "C" fn on_focus_out(
    _widget: *mut c_void,
    _event: *mut c_void,
    user_data: *mut c_void,
) -> c_int {
    if let Some(state) = upgrade_live(user_data) {
        state.focused.set(false);
        run_app_code(AppCode::EventHandler, || {
            (state.callbacks.on_focus_change)(false);
        });
    }
    0
}

unsafe extern "C" fn on_key_press(
    _widget: *mut c_void,
    event: *mut GdkEventKey,
    user_data: *mut c_void,
) -> c_int {
    if !event.is_null()
        // SAFETY: `event` is a valid `GdkEventKey*` delivered by GTK's `key-press-event`.
        && unsafe { (*event).keyval } == GDK_KEY_ESCAPE
        && let Some(state) = upgrade_live(user_data)
    {
        run_app_code(AppCode::EventHandler, || {
            (state.callbacks.on_escape_key)();
        });
    }
    0
}

unsafe extern "C" fn on_script_message(
    _manager: *mut c_void,
    js_result: *mut c_void,
    user_data: *mut c_void,
) {
    let Some(state) = upgrade_live(user_data) else {
        return;
    };
    if js_result.is_null() {
        return;
    }

    let api = state.api;
    // SAFETY: `js_result` is a valid `WebKitJavascriptResult*` borrowed for this signal callback.
    let payload = unsafe {
        let jsc_val = (api.webkit_javascript_result_get_js_value)(js_result);
        if jsc_val.is_null() {
            return;
        }
        let raw = if (api.jsc_value_is_string)(jsc_val) != 0 {
            (api.jsc_value_to_string)(jsc_val)
        } else {
            (api.jsc_value_to_json)(jsc_val, 0)
        };
        if raw.is_null() {
            return;
        }
        let text = c_str_to_string(raw);
        (api.g_free)(raw.cast());
        text
    };

    if payload.len() > MAX_IPC_BYTES {
        return;
    }

    run_app_code(AppCode::EventHandler, || {
        (state.callbacks.on_message)(&payload);
    });
}

unsafe extern "C" fn on_download_started(
    _context: *mut c_void,
    download: *mut c_void,
    user_data: *mut c_void,
) {
    let Some(state) = upgrade_live(user_data) else {
        return;
    };
    if download.is_null() {
        return;
    }

    let api = state.api;
    // Only handle downloads originating from this specific WebKitWebView (a persistent
    // WebKitWebContext can be shared by multiple WebViews).
    // SAFETY: querying the owning `WebKitWebView*` of `download`.
    let owner = unsafe { (api.webkit_download_get_web_view)(download) };
    if owner != state.webview {
        return;
    }

    // SAFETY: connecting `decide-destination` to the `WebKitDownload` with a weak state handle.
    unsafe {
        let _ = connect_weak(
            api,
            download,
            c"decide-destination",
            on_decide_destination as *const c_void,
            &state,
        );
    }
}

unsafe extern "C" fn on_decide_destination(
    download: *mut c_void,
    suggested_filename: *const c_char,
    user_data: *mut c_void,
) -> c_int {
    let Some(state) = upgrade_live(user_data) else {
        return 0;
    };
    let api = state.api;

    // SAFETY: reading request URI, response MIME type, content length, and suggested filename.
    let (url, mime_type, total_bytes, suggested) = unsafe {
        let req = (api.webkit_download_get_request)(download);
        let url = if req.is_null() {
            String::new()
        } else {
            c_str_to_string((api.webkit_uri_request_get_uri)(req))
        };
        let resp = (api.webkit_download_get_response)(download);
        let (mime, total) = if resp.is_null() {
            (None, None)
        } else {
            let m = c_str_to_string((api.webkit_uri_response_get_mime_type)(resp));
            let len = (api.webkit_uri_response_get_content_length)(resp);
            (
                if m.is_empty() { None } else { Some(m) },
                (len > 0).then_some(len),
            )
        };
        let suggested = c_str_to_string(suggested_filename);
        (url, mime, total, suggested)
    };

    let dl_req = DownloadRequest {
        url,
        suggested_filename: suggested,
        mime_type,
        total_bytes,
    };
    let decision = run_app_returning(|| (state.callbacks.on_download)(&dl_req))
        .unwrap_or(DownloadDecision::Cancel);

    match decision {
        DownloadDecision::Allow(path) => {
            let abs_path = if path.is_absolute() {
                path
            } else {
                std::env::current_dir()
                    .map(|cwd| cwd.join(&path))
                    .unwrap_or(path)
            };
            let c_path = to_cstring(&abs_path.to_string_lossy());
            let mut err: *mut GError = ptr::null_mut();
            // SAFETY: converting local filesystem path to a `file://` URI for WebKitGTK.
            unsafe {
                let uri = (api.g_filename_to_uri)(c_path.as_ptr(), ptr::null(), &mut err);
                if !uri.is_null() {
                    (api.webkit_download_set_destination)(download, uri);
                    (api.g_free)(uri.cast());
                } else {
                    if !err.is_null() {
                        (api.g_error_free)(err);
                    }
                    (api.webkit_download_cancel)(download);
                }
            }
        }
        DownloadDecision::Cancel => {
            // SAFETY: cancelling disallowed download.
            unsafe { (api.webkit_download_cancel)(download) };
        }
    }

    1
}

/// Per-`(WebKitWebContext, scheme)` registry mapping each requesting `WebKitWebView` pointer to
/// its registered [`CustomProtocolHandler`].
struct SchemeRegistry {
    registered_schemes: HashSet<(usize, String)>,
    handlers: HashMap<(usize, String), Vec<(usize, CustomProtocolHandler)>>,
}

impl SchemeRegistry {
    fn new() -> Self {
        Self {
            registered_schemes: HashSet::new(),
            handlers: HashMap::new(),
        }
    }
}

thread_local! {
    static SCHEMES: RefCell<SchemeRegistry> = RefCell::new(SchemeRegistry::new());
}

struct SchemeDispatchKey {
    api: &'static WebKitGtkApi,
    context_ptr: usize,
    scheme: String,
}

unsafe extern "C" fn drop_scheme_key(data: *mut c_void) {
    if !data.is_null() {
        // SAFETY: `data` was allocated via `Box::into_raw(Box::new(SchemeDispatchKey))`.
        unsafe { drop(Box::from_raw(data.cast::<SchemeDispatchKey>())) };
    }
}

/// Registers custom protocol handlers for `webview` on `web_context`, registering each scheme on
/// the underlying `WebKitWebContext` at most once.
pub(super) fn register_custom_protocols(
    api: &'static WebKitGtkApi,
    web_context: *mut c_void,
    webview: *mut c_void,
    protocols: &[(String, CustomProtocolHandler)],
) {
    let ctx_key = web_context as usize;
    let wv_key = webview as usize;

    for (scheme, handler) in protocols {
        let needs_register = SCHEMES.with(|reg| {
            let mut reg = reg.borrow_mut();
            let list = reg.handlers.entry((ctx_key, scheme.clone())).or_default();
            list.retain(|(id, _)| *id != wv_key);
            list.push((wv_key, handler.clone()));

            reg.registered_schemes.insert((ctx_key, scheme.clone()))
        });

        if needs_register {
            let c_scheme = to_cstring(scheme);
            let dispatch = Box::into_raw(Box::new(SchemeDispatchKey {
                api,
                context_ptr: ctx_key,
                scheme: scheme.clone(),
            }));
            // SAFETY: registering a custom URI scheme handler on `web_context` on the main thread.
            unsafe {
                (api.webkit_web_context_register_uri_scheme)(
                    web_context,
                    c_scheme.as_ptr(),
                    on_uri_scheme_request,
                    dispatch.cast(),
                    Some(drop_scheme_key),
                );
            }
        }
    }
}

/// Unregisters all custom protocol handlers owned by `webview` when it is destroyed.
///
/// For ephemeral contexts, also removes scheme registration entries for `web_context` because the
/// context is freed immediately and a future ephemeral context may reuse its memory address.
pub(super) fn unregister_custom_protocols(
    web_context: *mut c_void,
    webview: *mut c_void,
    ephemeral: bool,
) {
    let ctx_key = web_context as usize;
    let wv_key = webview as usize;

    SCHEMES.with(|reg| {
        let mut reg = reg.borrow_mut();
        reg.handlers.retain(|(c, _), list| {
            if *c == ctx_key {
                list.retain(|(id, _)| *id != wv_key);
                !list.is_empty()
            } else {
                true
            }
        });
        if ephemeral {
            reg.registered_schemes.retain(|(c, _)| *c != ctx_key);
        }
    });
}

unsafe extern "C" fn collect_soup_header(
    name: *const c_char,
    value: *const c_char,
    user_data: *mut c_void,
) {
    if user_data.is_null() {
        return;
    }
    // SAFETY: `user_data` is a live `&mut Vec<(String, String)>` for the duration of `foreach`.
    let out = unsafe { &mut *(user_data.cast::<Vec<(String, String)>>()) };
    // SAFETY: `name` and `value` are valid NUL-terminated C strings from LibSoup.
    let (k, v) = unsafe { (c_str_to_string(name), c_str_to_string(value)) };
    if !k.is_empty() {
        out.push((k, v));
    }
}

unsafe extern "C" fn on_uri_scheme_request(request: *mut c_void, user_data: *mut c_void) {
    if request.is_null() || user_data.is_null() {
        return;
    }
    // SAFETY: `user_data` is a live `SchemeDispatchKey` managed by `drop_scheme_key`.
    let key = unsafe { &*(user_data.cast::<SchemeDispatchKey>()) };
    let api = key.api;

    // SAFETY: querying the requesting `WebKitWebView*` and URI on the main thread.
    let (wv_ptr, url) = unsafe {
        (
            (api.webkit_uri_scheme_request_get_web_view)(request) as usize,
            c_str_to_string((api.webkit_uri_scheme_request_get_uri)(request)),
        )
    };

    let handler = SCHEMES.with(|reg| {
        let reg = reg.borrow();
        let list = reg.handlers.get(&(key.context_ptr, key.scheme.clone()))?;
        list.iter()
            .find(|(id, _)| *id == wv_ptr)
            .or_else(|| list.last())
            .map(|(_, h)| h.clone())
    });

    let Some(handler) = handler else {
        finish_scheme_error(api, request, "no custom protocol handler registered");
        return;
    };

    // Extract HTTP method, headers, and optional body (bounded to `MAX_IPC_BYTES`).
    // SAFETY: optional WebKitGTK 2.36/2.40 request metadata getters on live `request`.
    let (method, headers, body) = unsafe {
        let method = api
            .webkit_uri_scheme_request_get_http_method
            .map(|f| c_str_to_string(f(request)))
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "GET".to_owned());

        let mut headers: Vec<(String, String)> = Vec::new();
        if let Some(get_hdrs) = api.webkit_uri_scheme_request_get_http_headers {
            let soup_hdrs = get_hdrs(request);
            if !soup_hdrs.is_null() {
                (api.soup_message_headers_foreach)(
                    soup_hdrs,
                    collect_soup_header,
                    (&mut headers as *mut Vec<(String, String)>).cast(),
                );
            }
        }

        let mut body = Vec::new();
        if let Some(get_body) = api.webkit_uri_scheme_request_get_http_body {
            let stream = get_body(request);
            if !stream.is_null() {
                let mut buf = vec![0_u8; MAX_IPC_BYTES.min(64 * 1024)];
                loop {
                    let mut read_bytes: usize = 0;
                    let mut err: *mut GError = ptr::null_mut();
                    let ok = (api.g_input_stream_read_all)(
                        stream,
                        buf.as_mut_ptr().cast(),
                        buf.len(),
                        &mut read_bytes,
                        ptr::null_mut(),
                        &mut err,
                    );
                    if !err.is_null() {
                        let _ = take_gerror(api, err);
                    }
                    if read_bytes > 0 {
                        let remaining = MAX_IPC_BYTES.saturating_sub(body.len());
                        let take = read_bytes.min(remaining);
                        body.extend_from_slice(&buf[..take]);
                    }
                    if ok == 0 || read_bytes < buf.len() || body.len() >= MAX_IPC_BYTES {
                        break;
                    }
                }
                (api.g_object_unref)(stream);
            }
        }

        (method, headers, body)
    };

    let req = WebViewRequest {
        url,
        method,
        headers,
        body,
    };

    let Some(resp) = run_app_returning(|| handler(&req)) else {
        finish_scheme_error(api, request, "custom protocol handler panicked");
        return;
    };

    if resp.body.len() > MAX_CUSTOM_PROTOCOL_RESPONSE_BYTES {
        finish_scheme_error(
            api,
            request,
            &WebViewError::PayloadTooLarge {
                size: resp.body.len(),
                limit: MAX_CUSTOM_PROTOCOL_RESPONSE_BYTES,
            }
            .to_string(),
        );
        return;
    }

    // SAFETY: constructing a `GMemoryInputStream` owning a GLib-allocated copy of `resp.body`.
    let stream = unsafe {
        if resp.body.is_empty() {
            (api.g_memory_input_stream_new)()
        } else {
            let copy = (api.g_malloc)(resp.body.len());
            if copy.is_null() {
                finish_scheme_error(api, request, "out of memory allocating protocol response");
                return;
            }
            ptr::copy_nonoverlapping(resp.body.as_ptr(), copy.cast::<u8>(), resp.body.len());
            (api.g_memory_input_stream_new_from_data)(
                copy,
                as_gssize(resp.body.len()),
                Some(api.g_free),
            )
        }
    };

    if stream.is_null() {
        finish_scheme_error(api, request, "failed to create GMemoryInputStream");
        return;
    }

    let c_mime = to_cstring(&resp.content_type);
    if let (
        Some(new_resp),
        Some(set_status),
        Some(set_mime),
        Some(set_headers),
        Some(finish_resp),
    ) = (
        api.webkit_uri_scheme_response_new,
        api.webkit_uri_scheme_response_set_status,
        api.webkit_uri_scheme_response_set_content_type,
        api.webkit_uri_scheme_response_set_http_headers,
        api.webkit_uri_scheme_request_finish_with_response,
    ) {
        // SAFETY: populating `WebKitURISchemeResponse` with status, MIME type, and headers.
        unsafe {
            let wk_resp = new_resp(stream, resp.body.len() as i64);
            if !wk_resp.is_null() {
                set_status(wk_resp, u32::from(resp.status), ptr::null());
                set_mime(wk_resp, c_mime.as_ptr());

                if !resp.headers.is_empty() {
                    let hdrs = (api.soup_message_headers_new)(SOUP_MESSAGE_HEADERS_RESPONSE);
                    if !hdrs.is_null() {
                        for (name, value) in &resp.headers {
                            let clean_name = sanitize_header_fragment(name);
                            let clean_value = sanitize_header_fragment(value);
                            if !clean_name.is_empty() {
                                let c_k = to_cstring(&clean_name);
                                let c_v = to_cstring(&clean_value);
                                (api.soup_message_headers_append)(hdrs, c_k.as_ptr(), c_v.as_ptr());
                            }
                        }
                        // Ownership of `hdrs` transfers to `wk_resp`.
                        set_headers(wk_resp, hdrs);
                    }
                }

                finish_resp(request, wk_resp);
                (api.g_object_unref)(wk_resp);
                (api.g_object_unref)(stream);
                return;
            }
        }
    }

    // Fallback for older WebKitGTK builds without `WebKitURISchemeResponse`.
    // SAFETY: finishing `request` with raw stream and MIME type, then releasing our stream ref.
    unsafe {
        (api.webkit_uri_scheme_request_finish)(
            request,
            stream,
            resp.body.len() as i64,
            c_mime.as_ptr(),
        );
        (api.g_object_unref)(stream);
    }
}

fn finish_scheme_error(api: &WebKitGtkApi, request: *mut c_void, msg: &str) {
    let c_msg = to_cstring(msg);
    // SAFETY: creating a `GError`, handing it to `finish_error`, and freeing it.
    unsafe {
        let quark = (api.g_quark_from_static_string)(c"elg-webview-scheme-error".as_ptr());
        let err = (api.g_error_new_literal)(quark, 1, c_msg.as_ptr());
        if !err.is_null() {
            (api.webkit_uri_scheme_request_finish_error)(request, err);
            (api.g_error_free)(err);
        }
    }
}

pub(super) fn sanitize_header_fragment(value: &str) -> String {
    value
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}
