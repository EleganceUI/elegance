//! Runtime dynamic loader and C ABI bindings for GTK3, GDK3, GLib/GObject/GIO, LibSoup 3,
//! JavaScriptCore, X11, and WebKit2GTK 4.1 (`libwebkit2gtk-4.1.so.0`).
//!
//! Loading these shared libraries via `dlopen` keeps `--features webview` free of extra Cargo
//! crates and compile-time `-dev` headers while letting apps degrade cleanly with
//! [`WebViewError::Unavailable`] when WebKitGTK is not installed on a Linux system.

#![allow(dead_code)]

use crate::webview::WebViewError;
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_uint, c_ulong, c_void};
use std::ptr;
use std::sync::OnceLock;

/// `RTLD_LAZY | RTLD_LOCAL` on Linux glibc/musl.
const RTLD_LAZY: c_int = 0x0001;

/// `GTK_WINDOW_TOPLEVEL = 0`.
pub(super) const GTK_WINDOW_TOPLEVEL: c_int = 0;
/// `GDK_KEY_Escape = 0xff1b`.
pub(super) const GDK_KEY_ESCAPE: c_uint = 0xff1b;
/// X11 `RevertToParent = 2`.
pub(super) const X11_REVERT_TO_PARENT: c_int = 2;
/// X11 `CurrentTime = 0`.
pub(super) const X11_CURRENT_TIME: c_ulong = 0;

/// `SOUP_MESSAGE_HEADERS_RESPONSE = 1`.
pub(super) const SOUP_MESSAGE_HEADERS_RESPONSE: c_int = 1;
/// `SOUP_SAME_SITE_POLICY_NONE = 0`.
pub(super) const SOUP_SAME_SITE_POLICY_NONE: c_int = 0;
/// `SOUP_SAME_SITE_POLICY_LAX = 1`.
pub(super) const SOUP_SAME_SITE_POLICY_LAX: c_int = 1;
/// `SOUP_SAME_SITE_POLICY_STRICT = 2`.
pub(super) const SOUP_SAME_SITE_POLICY_STRICT: c_int = 2;

/// `WEBKIT_COOKIE_PERSISTENT_STORAGE_SQLITE = 1`.
pub(super) const WEBKIT_COOKIE_PERSISTENT_STORAGE_SQLITE: c_int = 1;
/// `WEBKIT_USER_CONTENT_INJECT_TOP_FRAME = 1`.
pub(super) const WEBKIT_USER_CONTENT_INJECT_TOP_FRAME: c_int = 1;
/// `WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START = 0`.
pub(super) const WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START: c_int = 0;

/// `WebKitLoadEvent` discriminants.
pub(super) const WEBKIT_LOAD_STARTED: c_int = 0;
pub(super) const WEBKIT_LOAD_REDIRECTED: c_int = 1;
pub(super) const WEBKIT_LOAD_COMMITTED: c_int = 2;
pub(super) const WEBKIT_LOAD_FINISHED: c_int = 3;

/// `WebKitPolicyDecisionType` discriminants.
pub(super) const WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION: c_int = 0;
pub(super) const WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION: c_int = 1;
pub(super) const WEBKIT_POLICY_DECISION_TYPE_RESPONSE: c_int = 2;

/// `WebKitAutoplayPolicy` discriminants.
pub(super) const WEBKIT_AUTOPLAY_ALLOW: c_int = 0;
pub(super) const WEBKIT_AUTOPLAY_ALLOW_WITHOUT_SOUND: c_int = 1;
pub(super) const WEBKIT_AUTOPLAY_DENY: c_int = 2;

/// `WebKitWebsiteDataTypes` flags.
pub(super) const WEBKIT_WEBSITE_DATA_MEMORY_CACHE: c_uint = 1 << 0;
pub(super) const WEBKIT_WEBSITE_DATA_DISK_CACHE: c_uint = 1 << 1;
pub(super) const WEBKIT_WEBSITE_DATA_OFFLINE_APPLICATION_CACHE: c_uint = 1 << 2;
pub(super) const WEBKIT_WEBSITE_DATA_SESSION_STORAGE: c_uint = 1 << 3;
pub(super) const WEBKIT_WEBSITE_DATA_LOCAL_STORAGE: c_uint = 1 << 4;
pub(super) const WEBKIT_WEBSITE_DATA_INDEXEDDB_DATABASES: c_uint = 1 << 6;
pub(super) const WEBKIT_WEBSITE_DATA_COOKIES: c_uint = 1 << 8;
pub(super) const WEBKIT_WEBSITE_DATA_SERVICE_WORKER_REGISTRATIONS: c_uint = 1 << 12;
pub(super) const WEBKIT_WEBSITE_DATA_DOM_CACHE: c_uint = 1 << 13;

pub(super) type GAsyncReadyCallback =
    unsafe extern "C" fn(source_object: *mut c_void, res: *mut c_void, user_data: *mut c_void);
pub(super) type GDestroyNotify = unsafe extern "C" fn(data: *mut c_void);
pub(super) type GSourceFunc = unsafe extern "C" fn(data: *mut c_void) -> c_int;
pub(super) type GClosureNotify = unsafe extern "C" fn(data: *mut c_void, closure: *mut c_void);
pub(super) type SoupMessageHeadersForeachFunc =
    unsafe extern "C" fn(name: *const c_char, value: *const c_char, user_data: *mut c_void);
pub(super) type WebKitURISchemeRequestCallback =
    unsafe extern "C" fn(request: *mut c_void, user_data: *mut c_void);
pub(super) type WebKitEvalJsFn = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    isize,
    *const c_char,
    *const c_char,
    *mut c_void,
    Option<GAsyncReadyCallback>,
    *mut c_void,
);
pub(super) type WebKitEvalJsFinishFn =
    unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut GError) -> *mut c_void;
pub(super) type WebKitRunJsFn = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    *mut c_void,
    Option<GAsyncReadyCallback>,
    *mut c_void,
);
pub(super) type WebKitGetAllCookiesFn =
    unsafe extern "C" fn(*mut c_void, *mut c_void, Option<GAsyncReadyCallback>, *mut c_void);
pub(super) type WebKitGetAllCookiesFinishFn =
    unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut GError) -> *mut GList;

#[repr(C)]
pub(super) struct GError {
    pub(super) domain: u32,
    pub(super) code: c_int,
    pub(super) message: *mut c_char,
}

#[repr(C)]
pub(super) struct GList {
    pub(super) data: *mut c_void,
    pub(super) next: *mut GList,
    pub(super) prev: *mut GList,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct GdkRGBA {
    pub(super) red: c_double,
    pub(super) green: c_double,
    pub(super) blue: c_double,
    pub(super) alpha: c_double,
}

#[repr(C)]
pub(super) struct GdkEventKey {
    pub(super) event_type: c_int,
    pub(super) window: *mut c_void,
    pub(super) send_event: i8,
    pub(super) time: u32,
    pub(super) state: c_uint,
    pub(super) keyval: c_uint,
    pub(super) length: c_int,
    pub(super) string: *mut c_char,
    pub(super) hardware_keycode: u16,
    pub(super) group: u8,
    pub(super) is_modifier: c_uint,
}

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// Dynamically resolved symbol table for the Linux WebKitGTK 4.1 stack.
pub(super) struct WebKitGtkApi {
    // GLib
    pub(super) g_free: unsafe extern "C" fn(*mut c_void),
    pub(super) g_malloc: unsafe extern "C" fn(usize) -> *mut c_void,
    pub(super) g_error_free: unsafe extern "C" fn(*mut GError),
    pub(super) g_error_new_literal: unsafe extern "C" fn(u32, c_int, *const c_char) -> *mut GError,
    pub(super) g_quark_from_static_string: unsafe extern "C" fn(*const c_char) -> u32,
    pub(super) g_list_free_full: unsafe extern "C" fn(*mut GList, GDestroyNotify),
    pub(super) g_main_context_iteration: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    pub(super) g_main_context_pending: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) g_idle_add: unsafe extern "C" fn(GSourceFunc, *mut c_void) -> c_uint,
    pub(super) g_date_time_new_from_unix_utc: unsafe extern "C" fn(i64) -> *mut c_void,
    pub(super) g_date_time_to_unix: unsafe extern "C" fn(*mut c_void) -> i64,
    pub(super) g_date_time_unref: unsafe extern "C" fn(*mut c_void),
    pub(super) g_filename_to_uri:
        unsafe extern "C" fn(*const c_char, *const c_char, *mut *mut GError) -> *mut c_char,

    // GObject
    pub(super) g_object_new: unsafe extern "C" fn(usize, *const c_char, ...) -> *mut c_void,
    pub(super) g_object_ref: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) g_object_ref_sink: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) g_object_unref: unsafe extern "C" fn(*mut c_void),
    pub(super) g_signal_connect_data: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        *const c_void,
        *mut c_void,
        Option<GClosureNotify>,
        c_uint,
    ) -> c_ulong,
    pub(super) g_signal_handler_disconnect: unsafe extern "C" fn(*mut c_void, c_ulong),

    // GIO
    pub(super) g_memory_input_stream_new: unsafe extern "C" fn() -> *mut c_void,
    pub(super) g_memory_input_stream_new_from_data:
        unsafe extern "C" fn(*const c_void, isize, Option<GDestroyNotify>) -> *mut c_void,
    pub(super) g_input_stream_read_all: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        usize,
        *mut usize,
        *mut c_void,
        *mut *mut GError,
    ) -> c_int,

    // GDK 3 + X11
    pub(super) gdk_display_get_default: unsafe extern "C" fn() -> *mut c_void,
    pub(super) gdk_set_allowed_backends: unsafe extern "C" fn(*const c_char),
    pub(super) gdk_screen_get_rgba_visual: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) gdk_window_get_scale_factor: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) gdk_x11_window_get_xid: unsafe extern "C" fn(*mut c_void) -> c_ulong,
    pub(super) gdk_x11_display_get_xdisplay: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) x_reparent_window:
        unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong, c_int, c_int) -> c_int,
    pub(super) x_move_resize_window:
        unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_uint, c_uint) -> c_int,
    pub(super) x_set_input_focus:
        unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_ulong) -> c_int,
    pub(super) x_sync: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,

    // GTK 3
    pub(super) gtk_init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int,
    pub(super) gtk_window_new: unsafe extern "C" fn(c_int) -> *mut c_void,
    pub(super) gtk_window_set_decorated: unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) gtk_window_set_skip_taskbar_hint: unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) gtk_window_set_skip_pager_hint: unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) gtk_window_set_accept_focus: unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) gtk_window_resize: unsafe extern "C" fn(*mut c_void, c_int, c_int),
    pub(super) gtk_fixed_new: unsafe extern "C" fn() -> *mut c_void,
    pub(super) gtk_fixed_put: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, c_int),
    pub(super) gtk_fixed_move: unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, c_int),
    pub(super) gtk_container_add: unsafe extern "C" fn(*mut c_void, *mut c_void),
    pub(super) gtk_widget_set_app_paintable: unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) gtk_widget_get_screen: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) gtk_widget_get_display: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) gtk_widget_set_visual: unsafe extern "C" fn(*mut c_void, *mut c_void),
    pub(super) gtk_widget_realize: unsafe extern "C" fn(*mut c_void),
    pub(super) gtk_widget_get_window: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) gtk_widget_set_size_request: unsafe extern "C" fn(*mut c_void, c_int, c_int),
    pub(super) gtk_widget_show_all: unsafe extern "C" fn(*mut c_void),
    pub(super) gtk_widget_hide: unsafe extern "C" fn(*mut c_void),
    pub(super) gtk_widget_grab_focus: unsafe extern "C" fn(*mut c_void),
    pub(super) gtk_widget_destroy: unsafe extern "C" fn(*mut c_void),

    // LibSoup 3
    pub(super) soup_cookie_new: unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        *const c_char,
        *const c_char,
        c_int,
    ) -> *mut c_void,
    pub(super) soup_cookie_free: unsafe extern "C" fn(*mut c_void),
    pub(super) soup_cookie_get_name: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) soup_cookie_get_value: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) soup_cookie_get_domain: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) soup_cookie_get_path: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) soup_cookie_get_expires: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) soup_cookie_set_expires: unsafe extern "C" fn(*mut c_void, *mut c_void),
    pub(super) soup_cookie_get_http_only: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) soup_cookie_set_http_only: unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) soup_cookie_get_secure: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) soup_cookie_set_secure: unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) soup_cookie_get_same_site_policy: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) soup_cookie_set_same_site_policy: unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) soup_message_headers_new: unsafe extern "C" fn(c_int) -> *mut c_void,
    pub(super) soup_message_headers_append:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char),
    pub(super) soup_message_headers_foreach:
        unsafe extern "C" fn(*mut c_void, SoupMessageHeadersForeachFunc, *mut c_void),

    // JavaScriptCore 4.1
    pub(super) jsc_value_is_undefined: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) jsc_value_is_null: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) jsc_value_is_string: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) jsc_value_to_string: unsafe extern "C" fn(*mut c_void) -> *mut c_char,
    pub(super) jsc_value_to_json: unsafe extern "C" fn(*mut c_void, c_uint) -> *mut c_char,

    // WebKit2GTK 4.1
    pub(super) webkit_web_view_get_type: unsafe extern "C" fn() -> usize,
    pub(super) webkit_website_data_manager_new:
        unsafe extern "C" fn(*const c_char, ...) -> *mut c_void,
    pub(super) webkit_website_data_manager_new_ephemeral: unsafe extern "C" fn() -> *mut c_void,
    pub(super) webkit_website_data_manager_get_cookie_manager:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_website_data_manager_clear: unsafe extern "C" fn(
        *mut c_void,
        c_uint,
        i64,
        *mut c_void,
        Option<GAsyncReadyCallback>,
        *mut c_void,
    ),
    pub(super) webkit_web_context_new_with_website_data_manager:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_web_context_register_uri_scheme: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        WebKitURISchemeRequestCallback,
        *mut c_void,
        Option<GDestroyNotify>,
    ),
    pub(super) webkit_user_content_manager_new: unsafe extern "C" fn() -> *mut c_void,
    pub(super) webkit_user_content_manager_add_script:
        unsafe extern "C" fn(*mut c_void, *mut c_void),
    pub(super) webkit_user_content_manager_register_script_message_handler:
        unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    pub(super) webkit_user_content_manager_unregister_script_message_handler:
        unsafe extern "C" fn(*mut c_void, *const c_char),
    pub(super) webkit_user_script_new: unsafe extern "C" fn(
        *const c_char,
        c_int,
        c_int,
        *const *const c_char,
        *const *const c_char,
    ) -> *mut c_void,
    pub(super) webkit_user_script_unref: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_settings_new: unsafe extern "C" fn() -> *mut c_void,
    pub(super) webkit_settings_set_enable_developer_extras:
        unsafe extern "C" fn(*mut c_void, c_int),
    pub(super) webkit_settings_set_user_agent: unsafe extern "C" fn(*mut c_void, *const c_char),
    pub(super) webkit_website_policies_new_with_policies:
        Option<unsafe extern "C" fn(*const c_char, ...) -> *mut c_void>,

    // Navigation & view methods
    pub(super) webkit_web_view_load_uri: unsafe extern "C" fn(*mut c_void, *const c_char),
    pub(super) webkit_web_view_load_html:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char),
    pub(super) webkit_web_view_load_request: unsafe extern "C" fn(*mut c_void, *mut c_void),
    pub(super) webkit_web_view_go_back: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_web_view_go_forward: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_web_view_reload: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_web_view_stop_loading: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_web_view_can_go_back: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) webkit_web_view_can_go_forward: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) webkit_web_view_get_uri: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) webkit_web_view_get_title: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) webkit_web_view_is_loading: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) webkit_web_view_get_estimated_load_progress:
        unsafe extern "C" fn(*mut c_void) -> c_double,
    pub(super) webkit_web_view_set_zoom_level: unsafe extern "C" fn(*mut c_void, c_double),
    pub(super) webkit_web_view_set_background_color:
        unsafe extern "C" fn(*mut c_void, *const GdkRGBA),
    pub(super) webkit_web_view_get_inspector: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_web_inspector_show: unsafe extern "C" fn(*mut c_void),

    // JS evaluation (2.40+ `evaluate_javascript` preferred, legacy `run_javascript` fallback)
    pub(super) webkit_web_view_evaluate_javascript: Option<WebKitEvalJsFn>,
    pub(super) webkit_web_view_evaluate_javascript_finish: Option<WebKitEvalJsFinishFn>,
    pub(super) webkit_web_view_run_javascript: Option<WebKitRunJsFn>,
    pub(super) webkit_web_view_run_javascript_finish: Option<WebKitEvalJsFinishFn>,
    pub(super) webkit_javascript_result_get_js_value:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_javascript_result_unref: unsafe extern "C" fn(*mut c_void),

    // URI requests, responses, policies, downloads, schemes
    pub(super) webkit_uri_request_new: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    pub(super) webkit_uri_request_get_uri: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) webkit_uri_request_get_http_headers:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_uri_response_get_mime_type:
        unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) webkit_uri_response_get_content_length: unsafe extern "C" fn(*mut c_void) -> u64,
    pub(super) webkit_navigation_policy_decision_get_navigation_action:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_navigation_action_get_request:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_navigation_action_is_user_gesture: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) webkit_navigation_action_get_frame_name:
        Option<unsafe extern "C" fn(*mut c_void) -> *const c_char>,
    pub(super) webkit_response_policy_decision_is_mime_type_supported:
        unsafe extern "C" fn(*mut c_void) -> c_int,
    pub(super) webkit_policy_decision_use: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_policy_decision_ignore: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_policy_decision_download: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_download_get_web_view: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_download_get_request: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_download_get_response: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_download_set_destination: unsafe extern "C" fn(*mut c_void, *const c_char),
    pub(super) webkit_download_cancel: unsafe extern "C" fn(*mut c_void),
    pub(super) webkit_uri_scheme_request_get_uri:
        unsafe extern "C" fn(*mut c_void) -> *const c_char,
    pub(super) webkit_uri_scheme_request_get_web_view:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(super) webkit_uri_scheme_request_get_http_method:
        Option<unsafe extern "C" fn(*mut c_void) -> *const c_char>,
    pub(super) webkit_uri_scheme_request_get_http_headers:
        Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub(super) webkit_uri_scheme_request_get_http_body:
        Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub(super) webkit_uri_scheme_request_finish:
        unsafe extern "C" fn(*mut c_void, *mut c_void, i64, *const c_char),
    pub(super) webkit_uri_scheme_request_finish_error:
        unsafe extern "C" fn(*mut c_void, *const GError),
    pub(super) webkit_uri_scheme_response_new:
        Option<unsafe extern "C" fn(*mut c_void, i64) -> *mut c_void>,
    pub(super) webkit_uri_scheme_response_set_status:
        Option<unsafe extern "C" fn(*mut c_void, c_uint, *const c_char)>,
    pub(super) webkit_uri_scheme_response_set_content_type:
        Option<unsafe extern "C" fn(*mut c_void, *const c_char)>,
    pub(super) webkit_uri_scheme_response_set_http_headers:
        Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    pub(super) webkit_uri_scheme_request_finish_with_response:
        Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,

    // Cookie manager
    pub(super) webkit_cookie_manager_set_persistent_storage:
        unsafe extern "C" fn(*mut c_void, *const c_char, c_int),
    pub(super) webkit_cookie_manager_get_cookies: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        Option<GAsyncReadyCallback>,
        *mut c_void,
    ),
    pub(super) webkit_cookie_manager_get_cookies_finish:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut GError) -> *mut GList,
    pub(super) webkit_cookie_manager_get_all_cookies: Option<WebKitGetAllCookiesFn>,
    pub(super) webkit_cookie_manager_get_all_cookies_finish: Option<WebKitGetAllCookiesFinishFn>,
    pub(super) webkit_cookie_manager_add_cookie: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        Option<GAsyncReadyCallback>,
        *mut c_void,
    ),
    pub(super) webkit_cookie_manager_add_cookie_finish:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut GError) -> c_int,
    pub(super) webkit_cookie_manager_delete_cookie: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        *mut c_void,
        Option<GAsyncReadyCallback>,
        *mut c_void,
    ),
}

// SAFETY: `WebKitGtkApi` contains only immutable C function pointers loaded once for the process.
unsafe impl Send for WebKitGtkApi {}
unsafe impl Sync for WebKitGtkApi {}

static API: OnceLock<Result<WebKitGtkApi, String>> = OnceLock::new();

impl WebKitGtkApi {
    /// Returns the loaded WebKitGTK 4.1 API if already initialized (without triggering `dlopen`).
    pub(super) fn loaded() -> Option<&'static Self> {
        API.get().and_then(|res| res.as_ref().ok())
    }

    /// Loads WebKit2GTK 4.1 and GTK3 via `dlopen` once per process and initializes GTK on X11.
    pub(super) fn load() -> Result<&'static Self, WebViewError> {
        API.get_or_init(Self::load_inner)
            .as_ref()
            .map_err(|msg| WebViewError::Unavailable(msg.clone()))
    }

    fn load_inner() -> Result<Self, String> {
        let webkit = open_library(&["libwebkit2gtk-4.1.so.0", "libwebkit2gtk-4.1.so"])?;
        let gtk = open_library(&["libgtk-3.so.0", "libgtk-3.so"])?;
        let gdk = open_library(&["libgdk-3.so.0", "libgdk-3.so"])?;
        let gobject = open_library(&["libgobject-2.0.so.0", "libgobject-2.0.so"])?;
        let glib = open_library(&["libglib-2.0.so.0", "libglib-2.0.so"])?;
        let gio = open_library(&["libgio-2.0.so.0", "libgio-2.0.so"])?;
        let soup = open_library(&["libsoup-3.0.so.0", "libsoup-3.0.so"])?;
        let jsc = open_library(&[
            "libjavascriptcoregtk-4.1.so.0",
            "libjavascriptcoregtk-4.1.so",
        ])?;
        let x11 = open_library(&["libX11.so.6", "libX11.so"])?;

        // SAFETY: every symbol is resolved from its matching shared library with the exact C ABI
        // signature documented by GTK3, GLib, GIO, LibSoup 3, JavaScriptCore 4.1, and WebKit2GTK 4.1.
        let api = unsafe {
            Self {
                g_free: req_sym(glib, c"g_free")?,
                g_malloc: req_sym(glib, c"g_malloc")?,
                g_error_free: req_sym(glib, c"g_error_free")?,
                g_error_new_literal: req_sym(glib, c"g_error_new_literal")?,
                g_quark_from_static_string: req_sym(glib, c"g_quark_from_static_string")?,
                g_list_free_full: req_sym(glib, c"g_list_free_full")?,
                g_main_context_iteration: req_sym(glib, c"g_main_context_iteration")?,
                g_main_context_pending: req_sym(glib, c"g_main_context_pending")?,
                g_idle_add: req_sym(glib, c"g_idle_add")?,
                g_date_time_new_from_unix_utc: req_sym(glib, c"g_date_time_new_from_unix_utc")?,
                g_date_time_to_unix: req_sym(glib, c"g_date_time_to_unix")?,
                g_date_time_unref: req_sym(glib, c"g_date_time_unref")?,
                g_filename_to_uri: req_sym(glib, c"g_filename_to_uri")?,

                g_object_new: req_sym(gobject, c"g_object_new")?,
                g_object_ref: req_sym(gobject, c"g_object_ref")?,
                g_object_ref_sink: req_sym(gobject, c"g_object_ref_sink")?,
                g_object_unref: req_sym(gobject, c"g_object_unref")?,
                g_signal_connect_data: req_sym(gobject, c"g_signal_connect_data")?,
                g_signal_handler_disconnect: req_sym(gobject, c"g_signal_handler_disconnect")?,

                g_memory_input_stream_new: req_sym(gio, c"g_memory_input_stream_new")?,
                g_memory_input_stream_new_from_data: req_sym(
                    gio,
                    c"g_memory_input_stream_new_from_data",
                )?,
                g_input_stream_read_all: req_sym(gio, c"g_input_stream_read_all")?,

                gdk_display_get_default: req_sym(gdk, c"gdk_display_get_default")?,
                gdk_set_allowed_backends: req_sym(gdk, c"gdk_set_allowed_backends")?,
                gdk_screen_get_rgba_visual: req_sym(gdk, c"gdk_screen_get_rgba_visual")?,
                gdk_window_get_scale_factor: req_sym(gdk, c"gdk_window_get_scale_factor")?,
                gdk_x11_window_get_xid: req_sym(gdk, c"gdk_x11_window_get_xid")?,
                gdk_x11_display_get_xdisplay: req_sym(gdk, c"gdk_x11_display_get_xdisplay")?,
                x_reparent_window: req_sym(x11, c"XReparentWindow")?,
                x_move_resize_window: req_sym(x11, c"XMoveResizeWindow")?,
                x_set_input_focus: req_sym(x11, c"XSetInputFocus")?,
                x_sync: req_sym(x11, c"XSync")?,

                gtk_init_check: req_sym(gtk, c"gtk_init_check")?,
                gtk_window_new: req_sym(gtk, c"gtk_window_new")?,
                gtk_window_set_decorated: req_sym(gtk, c"gtk_window_set_decorated")?,
                gtk_window_set_skip_taskbar_hint: req_sym(
                    gtk,
                    c"gtk_window_set_skip_taskbar_hint",
                )?,
                gtk_window_set_skip_pager_hint: req_sym(gtk, c"gtk_window_set_skip_pager_hint")?,
                gtk_window_set_accept_focus: req_sym(gtk, c"gtk_window_set_accept_focus")?,
                gtk_window_resize: req_sym(gtk, c"gtk_window_resize")?,
                gtk_fixed_new: req_sym(gtk, c"gtk_fixed_new")?,
                gtk_fixed_put: req_sym(gtk, c"gtk_fixed_put")?,
                gtk_fixed_move: req_sym(gtk, c"gtk_fixed_move")?,
                gtk_container_add: req_sym(gtk, c"gtk_container_add")?,
                gtk_widget_set_app_paintable: req_sym(gtk, c"gtk_widget_set_app_paintable")?,
                gtk_widget_get_screen: req_sym(gtk, c"gtk_widget_get_screen")?,
                gtk_widget_get_display: req_sym(gtk, c"gtk_widget_get_display")?,
                gtk_widget_set_visual: req_sym(gtk, c"gtk_widget_set_visual")?,
                gtk_widget_realize: req_sym(gtk, c"gtk_widget_realize")?,
                gtk_widget_get_window: req_sym(gtk, c"gtk_widget_get_window")?,
                gtk_widget_set_size_request: req_sym(gtk, c"gtk_widget_set_size_request")?,
                gtk_widget_show_all: req_sym(gtk, c"gtk_widget_show_all")?,
                gtk_widget_hide: req_sym(gtk, c"gtk_widget_hide")?,
                gtk_widget_grab_focus: req_sym(gtk, c"gtk_widget_grab_focus")?,
                gtk_widget_destroy: req_sym(gtk, c"gtk_widget_destroy")?,

                soup_cookie_new: req_sym(soup, c"soup_cookie_new")?,
                soup_cookie_free: req_sym(soup, c"soup_cookie_free")?,
                soup_cookie_get_name: req_sym(soup, c"soup_cookie_get_name")?,
                soup_cookie_get_value: req_sym(soup, c"soup_cookie_get_value")?,
                soup_cookie_get_domain: req_sym(soup, c"soup_cookie_get_domain")?,
                soup_cookie_get_path: req_sym(soup, c"soup_cookie_get_path")?,
                soup_cookie_get_expires: req_sym(soup, c"soup_cookie_get_expires")?,
                soup_cookie_set_expires: req_sym(soup, c"soup_cookie_set_expires")?,
                soup_cookie_get_http_only: req_sym(soup, c"soup_cookie_get_http_only")?,
                soup_cookie_set_http_only: req_sym(soup, c"soup_cookie_set_http_only")?,
                soup_cookie_get_secure: req_sym(soup, c"soup_cookie_get_secure")?,
                soup_cookie_set_secure: req_sym(soup, c"soup_cookie_set_secure")?,
                soup_cookie_get_same_site_policy: req_sym(
                    soup,
                    c"soup_cookie_get_same_site_policy",
                )?,
                soup_cookie_set_same_site_policy: req_sym(
                    soup,
                    c"soup_cookie_set_same_site_policy",
                )?,
                soup_message_headers_new: req_sym(soup, c"soup_message_headers_new")?,
                soup_message_headers_append: req_sym(soup, c"soup_message_headers_append")?,
                soup_message_headers_foreach: req_sym(soup, c"soup_message_headers_foreach")?,

                jsc_value_is_undefined: req_sym(jsc, c"jsc_value_is_undefined")?,
                jsc_value_is_null: req_sym(jsc, c"jsc_value_is_null")?,
                jsc_value_is_string: req_sym(jsc, c"jsc_value_is_string")?,
                jsc_value_to_string: req_sym(jsc, c"jsc_value_to_string")?,
                jsc_value_to_json: req_sym(jsc, c"jsc_value_to_json")?,

                webkit_web_view_get_type: req_sym(webkit, c"webkit_web_view_get_type")?,
                webkit_website_data_manager_new: req_sym(
                    webkit,
                    c"webkit_website_data_manager_new",
                )?,
                webkit_website_data_manager_new_ephemeral: req_sym(
                    webkit,
                    c"webkit_website_data_manager_new_ephemeral",
                )?,
                webkit_website_data_manager_get_cookie_manager: req_sym(
                    webkit,
                    c"webkit_website_data_manager_get_cookie_manager",
                )?,
                webkit_website_data_manager_clear: req_sym(
                    webkit,
                    c"webkit_website_data_manager_clear",
                )?,
                webkit_web_context_new_with_website_data_manager: req_sym(
                    webkit,
                    c"webkit_web_context_new_with_website_data_manager",
                )?,
                webkit_web_context_register_uri_scheme: req_sym(
                    webkit,
                    c"webkit_web_context_register_uri_scheme",
                )?,
                webkit_user_content_manager_new: req_sym(
                    webkit,
                    c"webkit_user_content_manager_new",
                )?,
                webkit_user_content_manager_add_script: req_sym(
                    webkit,
                    c"webkit_user_content_manager_add_script",
                )?,
                webkit_user_content_manager_register_script_message_handler: req_sym(
                    webkit,
                    c"webkit_user_content_manager_register_script_message_handler",
                )?,
                webkit_user_content_manager_unregister_script_message_handler: req_sym(
                    webkit,
                    c"webkit_user_content_manager_unregister_script_message_handler",
                )?,
                webkit_user_script_new: req_sym(webkit, c"webkit_user_script_new")?,
                webkit_user_script_unref: req_sym(webkit, c"webkit_user_script_unref")?,
                webkit_settings_new: req_sym(webkit, c"webkit_settings_new")?,
                webkit_settings_set_enable_developer_extras: req_sym(
                    webkit,
                    c"webkit_settings_set_enable_developer_extras",
                )?,
                webkit_settings_set_user_agent: req_sym(webkit, c"webkit_settings_set_user_agent")?,
                webkit_website_policies_new_with_policies: opt_sym(
                    webkit,
                    c"webkit_website_policies_new_with_policies",
                ),

                webkit_web_view_load_uri: req_sym(webkit, c"webkit_web_view_load_uri")?,
                webkit_web_view_load_html: req_sym(webkit, c"webkit_web_view_load_html")?,
                webkit_web_view_load_request: req_sym(webkit, c"webkit_web_view_load_request")?,
                webkit_web_view_go_back: req_sym(webkit, c"webkit_web_view_go_back")?,
                webkit_web_view_go_forward: req_sym(webkit, c"webkit_web_view_go_forward")?,
                webkit_web_view_reload: req_sym(webkit, c"webkit_web_view_reload")?,
                webkit_web_view_stop_loading: req_sym(webkit, c"webkit_web_view_stop_loading")?,
                webkit_web_view_can_go_back: req_sym(webkit, c"webkit_web_view_can_go_back")?,
                webkit_web_view_can_go_forward: req_sym(webkit, c"webkit_web_view_can_go_forward")?,
                webkit_web_view_get_uri: req_sym(webkit, c"webkit_web_view_get_uri")?,
                webkit_web_view_get_title: req_sym(webkit, c"webkit_web_view_get_title")?,
                webkit_web_view_is_loading: req_sym(webkit, c"webkit_web_view_is_loading")?,
                webkit_web_view_get_estimated_load_progress: req_sym(
                    webkit,
                    c"webkit_web_view_get_estimated_load_progress",
                )?,
                webkit_web_view_set_zoom_level: req_sym(webkit, c"webkit_web_view_set_zoom_level")?,
                webkit_web_view_set_background_color: req_sym(
                    webkit,
                    c"webkit_web_view_set_background_color",
                )?,
                webkit_web_view_get_inspector: req_sym(webkit, c"webkit_web_view_get_inspector")?,
                webkit_web_inspector_show: req_sym(webkit, c"webkit_web_inspector_show")?,

                webkit_web_view_evaluate_javascript: opt_sym(
                    webkit,
                    c"webkit_web_view_evaluate_javascript",
                ),
                webkit_web_view_evaluate_javascript_finish: opt_sym(
                    webkit,
                    c"webkit_web_view_evaluate_javascript_finish",
                ),
                webkit_web_view_run_javascript: opt_sym(webkit, c"webkit_web_view_run_javascript"),
                webkit_web_view_run_javascript_finish: opt_sym(
                    webkit,
                    c"webkit_web_view_run_javascript_finish",
                ),
                webkit_javascript_result_get_js_value: req_sym(
                    webkit,
                    c"webkit_javascript_result_get_js_value",
                )?,
                webkit_javascript_result_unref: req_sym(webkit, c"webkit_javascript_result_unref")?,

                webkit_uri_request_new: req_sym(webkit, c"webkit_uri_request_new")?,
                webkit_uri_request_get_uri: req_sym(webkit, c"webkit_uri_request_get_uri")?,
                webkit_uri_request_get_http_headers: req_sym(
                    webkit,
                    c"webkit_uri_request_get_http_headers",
                )?,
                webkit_uri_response_get_mime_type: req_sym(
                    webkit,
                    c"webkit_uri_response_get_mime_type",
                )?,
                webkit_uri_response_get_content_length: req_sym(
                    webkit,
                    c"webkit_uri_response_get_content_length",
                )?,
                webkit_navigation_policy_decision_get_navigation_action: req_sym(
                    webkit,
                    c"webkit_navigation_policy_decision_get_navigation_action",
                )?,
                webkit_navigation_action_get_request: req_sym(
                    webkit,
                    c"webkit_navigation_action_get_request",
                )?,
                webkit_navigation_action_is_user_gesture: req_sym(
                    webkit,
                    c"webkit_navigation_action_is_user_gesture",
                )?,
                webkit_navigation_action_get_frame_name: opt_sym(
                    webkit,
                    c"webkit_navigation_action_get_frame_name",
                ),
                webkit_response_policy_decision_is_mime_type_supported: req_sym(
                    webkit,
                    c"webkit_response_policy_decision_is_mime_type_supported",
                )?,
                webkit_policy_decision_use: req_sym(webkit, c"webkit_policy_decision_use")?,
                webkit_policy_decision_ignore: req_sym(webkit, c"webkit_policy_decision_ignore")?,
                webkit_policy_decision_download: req_sym(
                    webkit,
                    c"webkit_policy_decision_download",
                )?,
                webkit_download_get_web_view: req_sym(webkit, c"webkit_download_get_web_view")?,
                webkit_download_get_request: req_sym(webkit, c"webkit_download_get_request")?,
                webkit_download_get_response: req_sym(webkit, c"webkit_download_get_response")?,
                webkit_download_set_destination: req_sym(
                    webkit,
                    c"webkit_download_set_destination",
                )?,
                webkit_download_cancel: req_sym(webkit, c"webkit_download_cancel")?,
                webkit_uri_scheme_request_get_uri: req_sym(
                    webkit,
                    c"webkit_uri_scheme_request_get_uri",
                )?,
                webkit_uri_scheme_request_get_web_view: req_sym(
                    webkit,
                    c"webkit_uri_scheme_request_get_web_view",
                )?,
                webkit_uri_scheme_request_get_http_method: opt_sym(
                    webkit,
                    c"webkit_uri_scheme_request_get_http_method",
                ),
                webkit_uri_scheme_request_get_http_headers: opt_sym(
                    webkit,
                    c"webkit_uri_scheme_request_get_http_headers",
                ),
                webkit_uri_scheme_request_get_http_body: opt_sym(
                    webkit,
                    c"webkit_uri_scheme_request_get_http_body",
                ),
                webkit_uri_scheme_request_finish: req_sym(
                    webkit,
                    c"webkit_uri_scheme_request_finish",
                )?,
                webkit_uri_scheme_request_finish_error: req_sym(
                    webkit,
                    c"webkit_uri_scheme_request_finish_error",
                )?,
                webkit_uri_scheme_response_new: opt_sym(webkit, c"webkit_uri_scheme_response_new"),
                webkit_uri_scheme_response_set_status: opt_sym(
                    webkit,
                    c"webkit_uri_scheme_response_set_status",
                ),
                webkit_uri_scheme_response_set_content_type: opt_sym(
                    webkit,
                    c"webkit_uri_scheme_response_set_content_type",
                ),
                webkit_uri_scheme_response_set_http_headers: opt_sym(
                    webkit,
                    c"webkit_uri_scheme_response_set_http_headers",
                ),
                webkit_uri_scheme_request_finish_with_response: opt_sym(
                    webkit,
                    c"webkit_uri_scheme_request_finish_with_response",
                ),

                webkit_cookie_manager_set_persistent_storage: req_sym(
                    webkit,
                    c"webkit_cookie_manager_set_persistent_storage",
                )?,
                webkit_cookie_manager_get_cookies: req_sym(
                    webkit,
                    c"webkit_cookie_manager_get_cookies",
                )?,
                webkit_cookie_manager_get_cookies_finish: req_sym(
                    webkit,
                    c"webkit_cookie_manager_get_cookies_finish",
                )?,
                webkit_cookie_manager_get_all_cookies: opt_sym(
                    webkit,
                    c"webkit_cookie_manager_get_all_cookies",
                ),
                webkit_cookie_manager_get_all_cookies_finish: opt_sym(
                    webkit,
                    c"webkit_cookie_manager_get_all_cookies_finish",
                ),
                webkit_cookie_manager_add_cookie: req_sym(
                    webkit,
                    c"webkit_cookie_manager_add_cookie",
                )?,
                webkit_cookie_manager_add_cookie_finish: req_sym(
                    webkit,
                    c"webkit_cookie_manager_add_cookie_finish",
                )?,
                webkit_cookie_manager_delete_cookie: req_sym(
                    webkit,
                    c"webkit_cookie_manager_delete_cookie",
                )?,
            }
        };

        // Restrict GDK to X11 before `gtk_init_check` (if no GDK display is open yet) so child
        // windows can be reparented into winit's X11 window even when running under XWayland.
        // SAFETY: called once during one-time GTK initialization on the main thread.
        unsafe {
            if (api.gdk_display_get_default)().is_null() {
                (api.gdk_set_allowed_backends)(c"x11".as_ptr());
            }
            if (api.gtk_init_check)(ptr::null_mut(), ptr::null_mut()) == 0 {
                return Err(
                    "GTK3 failed to initialize on the X11 display (check DISPLAY)".to_owned(),
                );
            }
        }

        Ok(api)
    }
}

fn open_library(candidates: &[&str]) -> Result<*mut c_void, String> {
    let mut last_err = String::new();
    for name in candidates {
        let Ok(c_name) = CString::new(*name) else {
            continue;
        };
        // SAFETY: `c_name` is a valid NUL-terminated library soname.
        let handle = unsafe { dlopen(c_name.as_ptr(), RTLD_LAZY) };
        if !handle.is_null() {
            return Ok(handle);
        }
        // SAFETY: `dlerror` returns a thread-local C string describing the last loader failure.
        let err_ptr = unsafe { dlerror() };
        if !err_ptr.is_null() {
            // SAFETY: `err_ptr` is a valid NUL-terminated string from `dlerror`.
            last_err = unsafe { CStr::from_ptr(err_ptr) }
                .to_string_lossy()
                .into_owned();
        }
    }

    Err(format!(
        "could not load {} ({last_err}); install WebKitGTK 4.1 (for example libwebkit2gtk-4.1-0)",
        candidates[0]
    ))
}

unsafe fn req_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Result<T, String> {
    // SAFETY: `handle` came from `dlopen` and `name` is a valid NUL-terminated symbol name.
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return Err(format!(
            "missing required symbol `{}` in WebKitGTK/GTK3 runtime",
            name.to_string_lossy()
        ));
    }
    // SAFETY: `T` is a C function pointer matching the resolved symbol's ABI.
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

unsafe fn opt_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: `handle` came from `dlopen` and `name` is a valid NUL-terminated symbol name.
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `T` is a C function pointer matching the resolved symbol's ABI.
        Some(unsafe { std::mem::transmute_copy(&ptr) })
    }
}

/// Converts a borrowed nullable C string pointer into an owned Rust `String`.
pub(super) unsafe fn c_str_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: caller guarantees `ptr` is a valid NUL-terminated C string.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

/// Extracts and frees a `GError` message returned by GLib/WebKitGTK.
pub(super) unsafe fn take_gerror(api: &WebKitGtkApi, err: *mut GError) -> String {
    if err.is_null() {
        return "unknown WebKitGTK error".to_owned();
    }
    // SAFETY: `err` is a valid `GError` allocated by GLib/WebKitGTK.
    let msg = unsafe { c_str_to_string((*err).message) };
    // SAFETY: caller transfers ownership of `err` to `g_error_free`.
    unsafe { (api.g_error_free)(err) };
    if msg.is_empty() {
        "unknown WebKitGTK error".to_owned()
    } else {
        msg
    }
}

/// Converts a Rust `&str` to `CString`, replacing interior NUL bytes so FFI never panics.
pub(super) fn to_cstring(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| {
        let cleaned: Vec<u8> = s.bytes().filter(|&b| b != 0).collect();
        CString::new(cleaned).unwrap_or_default()
    })
}

/// Clamps a Rust `usize` length into GLib's signed `gssize` (`isize`).
pub(super) const fn as_gssize(len: usize) -> isize {
    if len > isize::MAX as usize {
        isize::MAX
    } else {
        len as isize
    }
}
