//! Windows embedded webview backend using WebView2 (`ICoreWebView2Controller`).
//!
//! Each mounted webview creates a lightweight clipping child `HWND` parented to the Elegance
//! window and hosts an `ICoreWebView2Controller` inside it. Positioning the child `HWND` at
//! `visible_rect` (`frame_in_sight`) and offsetting the WebView2 controller by
//! `drawn_frame - visible_rect` provides hardware-clipped scrolling without page reflow.

use crate::webview::json::{
    parse_json_optional_string, parse_json_string_array, parse_json_string_pairs,
    storage_clear_script, storage_entries_script, storage_get_script, storage_keys_script,
    storage_remove_script, storage_set_script,
};
use crate::webview::{
    AutoplayPolicy, CookieSameSite, CookiesCallback, CustomProtocolHandler, DownloadDecision,
    DownloadRequest, EvalResultCallback, MAX_IPC_BYTES, NavigationDecision,
    NavigationDecisionRequest, NewWindowDecision, NewWindowRequest, StorageEntriesCallback,
    StorageGetCallback, StorageKeysCallback, WEBVIEW2_IPC_BRIDGE_SCRIPT, WebStorageKind,
    WebViewBackend, WebViewBounds, WebViewCallbacks, WebViewConfig, WebViewCookie,
    WebViewDataKinds, WebViewError, WebViewInstance, WebViewLoadEvent, WebViewProfile,
    WebViewRequest, WebViewResponse, WebViewSource, clamp_zoom, escape_html_attr, validate_url,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_BROWSING_DATA_KINDS, COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE,
    COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES,
    COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB,
    COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE, COREWEBVIEW2_COLOR,
    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_2, ICoreWebView2_4,
    ICoreWebView2_13, ICoreWebView2Controller, ICoreWebView2Controller2,
    ICoreWebView2CustomSchemeRegistration, ICoreWebView2Environment, ICoreWebView2Environment2,
    ICoreWebView2Environment10, ICoreWebView2EnvironmentOptions, ICoreWebView2Profile2,
    ICoreWebView2Settings2,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, ClearBrowsingDataCompletedHandler,
    ContentLoadingEventHandler, CoreWebView2CustomSchemeRegistration,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DocumentTitleChangedEventHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler, FocusChangedEventHandler,
    GetCookiesCompletedHandler, HistoryChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, SourceChangedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, IStream};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOP, IDC_ARROW, IsChild, LoadCursorW,
    RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SetWindowPos,
    ShowWindow, WINDOW_EX_STYLE, WM_ERASEBKGND, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR};

const HOST_CLASS_NAME: &str = "EleganceWebViewHost";
/// Maximum number of commands buffered while WebView2 initializes asynchronously.
const MAX_PENDING_WIN32_COMMANDS: usize = 64;
static HOST_CLASS_REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
static NEXT_EPHEMERAL_ID: AtomicU64 = AtomicU64::new(1);

fn to_wide(text: &str) -> Vec<u16> {
    OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Registers the lightweight clipping child HWND class once per process.
fn ensure_host_class() -> Result<(), WebViewError> {
    HOST_CLASS_REGISTERED
        .get_or_init(|| {
            let class_name = to_wide(HOST_CLASS_NAME);
            // SAFETY: Win32 class registration with a valid module handle and static wndproc.
            unsafe {
                let hinstance: HINSTANCE = GetModuleHandleW(None)
                    .map_err(|e| format!("GetModuleHandleW failed: {e}"))?
                    .into();
                let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(host_wndproc),
                    hInstance: hinstance,
                    hCursor: cursor,
                    hbrBackground: HBRUSH::default(),
                    lpszClassName: PCWSTR(class_name.as_ptr()),
                    ..Default::default()
                };
                let atom = RegisterClassExW(&wc);
                if atom == 0 {
                    return Err("RegisterClassExW failed for EleganceWebViewHost".to_owned());
                }
            }
            Ok(())
        })
        .clone()
        .map_err(WebViewError::Platform)
}

unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    // SAFETY: forwarding unhandled window messages to the default Win32 procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_host_hwnd(parent: HWND) -> Result<HWND, WebViewError> {
    ensure_host_class()?;
    let class_name = to_wide(HOST_CLASS_NAME);
    // SAFETY: creating a child window owned by `parent` on the UI thread.
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)
            .map_err(|e| WebViewError::Platform(format!("GetModuleHandleW failed: {e}")))?
            .into();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(hinstance),
            None,
        )
        .map_err(|e| WebViewError::Platform(format!("CreateWindowExW failed: {e}")))?;

        Ok(hwnd)
    }
}

/// Computes the WebView2 user-data folder for `profile` and returns whether it is ephemeral (to
/// remove on teardown).
fn profile_data_folder(profile: &WebViewProfile) -> (PathBuf, bool) {
    let app_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Elegance".to_owned());

    match profile {
        WebViewProfile::Default => {
            let base = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            (base.join(app_name).join("WebView2").join("Default"), false)
        }
        WebViewProfile::Named(name) => {
            let base = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            (
                base.join(app_name)
                    .join("WebView2")
                    .join("Profiles")
                    .join(name),
                false,
            )
        }
        WebViewProfile::Ephemeral => {
            let pid = std::process::id();
            let seq = NEXT_EPHEMERAL_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("elegance-webview-ephemeral-{pid}-{seq}"));
            (dir, true)
        }
    }
}

/// Creates an `IStream` backed by an `HGLOBAL` copy of `bytes` for WebView2 custom protocol
/// responses.
fn bytes_to_stream(bytes: &[u8]) -> windows::core::Result<IStream> {
    // SAFETY: allocating movable global memory, copying bytes into it, and transferring ownership
    // to `CreateStreamOnHGlobal(..., true)`.
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        if !bytes.is_empty() {
            let ptr = GlobalLock(hglobal);
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
                let _ = GlobalUnlock(hglobal);
            }
        }
        let stream = CreateStreamOnHGlobal(hglobal, true)?;
        if bytes.is_empty() {
            stream.SetSize(0)?;
        }
        Ok(stream)
    }
}

fn sanitize_header_fragment(value: &str) -> String {
    value
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}

fn http_reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

fn html_with_optional_base(html: &str, base_url: Option<&str>) -> String {
    let Some(base) = base_url else {
        return html.to_owned();
    };
    let tag = format!("<base href=\"{}\">", escape_html_attr(base));
    let lower = html.to_ascii_lowercase();
    if let Some(idx) = lower.find("<head>") {
        let insert_at = idx + "<head>".len();
        let mut out = String::with_capacity(html.len() + tag.len());
        out.push_str(&html[..insert_at]);
        out.push_str(&tag);
        out.push_str(&html[insert_at..]);
        out
    } else {
        format!("{tag}{html}")
    }
}

/// WebView2 backend bound to one parent Elegance Win32 `HWND`.
pub(crate) struct Win32WebViewBackend {
    parent_hwnd: HWND,
}

impl Win32WebViewBackend {
    pub(crate) fn new(parent_hwnd: HWND) -> Self {
        Self { parent_hwnd }
    }
}

impl WebViewBackend for Win32WebViewBackend {
    fn create(
        &self,
        config: WebViewConfig,
        callbacks: WebViewCallbacks,
    ) -> Result<Box<dyn WebViewInstance>, WebViewError> {
        // Ensure STA COM apartment is initialized on the UI thread (ignore already-initialized).
        // SAFETY: safe Win32 COM initialization call.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }

        let host_hwnd = create_host_hwnd(self.parent_hwnd)?;
        let (data_folder, ephemeral_dir) = profile_data_folder(&config.profile);
        let is_ephemeral = matches!(config.profile, WebViewProfile::Ephemeral);
        let devtools_enabled = config.devtools;
        let transparent = config.transparent;

        let shared = Rc::new(RefCell::new(Win32State {
            parent_hwnd: self.parent_hwnd,
            host_hwnd: Some(host_hwnd),
            environment: None,
            controller: None,
            webview: None,
            destroyed: false,
            devtools_enabled,
            transparent,
            latest_bounds: None,
            pending: VecDeque::new(),
            ephemeral_dir: ephemeral_dir.then_some(data_folder.clone()),
        }));

        // Prepare WebView2 environment options (autoplay args + custom protocol schemes).
        let env_options: ICoreWebView2EnvironmentOptions = {
            let opts = CoreWebView2EnvironmentOptions::default();
            // SAFETY: `opts` is exclusively owned here before conversion to a COM interface.
            unsafe {
                if config.autoplay == AutoplayPolicy::Allow {
                    opts.set_additional_browser_arguments(
                        "--autoplay-policy=no-user-gesture-required".to_owned(),
                    );
                }
                if !config.custom_protocols.is_empty() {
                    let mut regs: Vec<Option<ICoreWebView2CustomSchemeRegistration>> =
                        Vec::with_capacity(config.custom_protocols.len());
                    for (scheme, _) in &config.custom_protocols {
                        let reg = CoreWebView2CustomSchemeRegistration::new(scheme.clone());
                        reg.set_treat_as_secure(true);
                        reg.set_has_authority_component(true);
                        regs.push(Some(reg.into()));
                    }
                    opts.set_scheme_registrations(regs);
                }
            }
            opts.into()
        };

        let shared_for_env = shared.clone();
        let config_cell = RefCell::new(Some(config));
        let callbacks_for_env = callbacks.clone();
        let data_folder_wide = HSTRING::from(data_folder.as_os_str());

        let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |hr, env_opt| {
                if let Err(err) = hr {
                    let msg = format!(
                        "WebView2 Runtime initialization failed ({err}); ensure Microsoft Edge WebView2 Runtime is installed"
                    );
                    fail_creation(&shared_for_env, &callbacks_for_env, msg);
                    return Ok(());
                }

                let Some(env) = env_opt else {
                    fail_creation(
                        &shared_for_env,
                        &callbacks_for_env,
                        "WebView2 returned no environment".to_owned(),
                    );
                    return Ok(());
                };

                let (destroyed, host_hwnd) = {
                    let state = shared_for_env.borrow();
                    (state.destroyed, state.host_hwnd)
                };
                if destroyed {
                    return Ok(());
                }
                let Some(host_hwnd) = host_hwnd else {
                    return Ok(());
                };

                shared_for_env.borrow_mut().environment = Some(env.clone());

                let shared_for_ctrl = shared_for_env.clone();
                let callbacks_for_ctrl = callbacks_for_env.clone();
                let config_for_ctrl = config_cell.borrow_mut().take();
                let env_for_ctrl = env.clone();

                let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |hr, ctrl_opt| {
                        if let Err(err) = hr {
                            fail_creation(
                                &shared_for_ctrl,
                                &callbacks_for_ctrl,
                                format!("WebView2 controller creation failed: {err}"),
                            );
                            return Ok(());
                        }
                        let Some(controller) = ctrl_opt else {
                            fail_creation(
                                &shared_for_ctrl,
                                &callbacks_for_ctrl,
                                "WebView2 returned no controller".to_owned(),
                            );
                            return Ok(());
                        };

                        if shared_for_ctrl.borrow().destroyed {
                            // SAFETY: closing a newly created controller after unmount.
                            unsafe {
                                let _ = controller.Close();
                            }
                            return Ok(());
                        }

                        let Some(config) = config_for_ctrl else {
                            return Ok(());
                        };

                        if let Err(err) = finish_controller_setup(
                            &shared_for_ctrl,
                            &env_for_ctrl,
                            controller,
                            config,
                            callbacks_for_ctrl.clone(),
                        ) {
                            fail_creation(
                                &shared_for_ctrl,
                                &callbacks_for_ctrl,
                                format!("WebView2 setup failed: {err}"),
                            );
                        }

                        Ok(())
                    },
                ));

                // Prefer `CreateCoreWebView2ControllerWithOptions` for Ephemeral InPrivate mode.
                let created = if is_ephemeral
                    && let Ok(env10) = env.cast::<ICoreWebView2Environment10>()
                    && let Ok(ctrl_opts) = unsafe { env10.CreateCoreWebView2ControllerOptions() }
                {
                    // SAFETY: valid COM controller options and host HWND on UI thread.
                    unsafe {
                        let _ = ctrl_opts.SetIsInPrivateModeEnabled(true);
                        env10.CreateCoreWebView2ControllerWithOptions(
                            host_hwnd,
                            &ctrl_opts,
                            &ctrl_handler,
                        )
                    }
                } else {
                    // SAFETY: valid COM environment and host HWND on UI thread.
                    unsafe { env.CreateCoreWebView2Controller(host_hwnd, &ctrl_handler) }
                };

                if let Err(err) = created {
                    fail_creation(
                        &shared_for_env,
                        &callbacks_for_env,
                        format!("CreateCoreWebView2Controller failed: {err}"),
                    );
                }

                Ok(())
            },
        ));

        // SAFETY: invoking WebView2 loader on the STA UI thread.
        let hr = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(data_folder_wide.as_ptr()),
                &env_options,
                &env_handler,
            )
        };

        if let Err(err) = hr {
            // Destroy the child host HWND immediately on fail-fast error.
            // SAFETY: valid child HWND created above.
            unsafe {
                let _ = DestroyWindow(host_hwnd);
            }
            shared.borrow_mut().host_hwnd = None;
            shared.borrow_mut().destroyed = true;
            return Err(WebViewError::Unavailable(format!(
                "WebView2 Runtime unavailable ({err})"
            )));
        }

        Ok(Box::new(Win32WebViewInstance { shared }))
    }
}

enum QueuedWin32Cmd {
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
    Focus,
}

impl QueuedWin32Cmd {
    fn is_pre_navigation(&self) -> bool {
        matches!(
            self,
            Self::SetCookie(_)
                | Self::DeleteCookie { .. }
                | Self::ClearCookies
                | Self::ClearData(_)
        )
    }

    fn fail_with(self, err: WebViewError) {
        match self {
            Self::EvalJsResult { on_result, .. } => on_result(Err(err)),
            Self::GetCookies { on_result, .. } => on_result(Err(err)),
            Self::StorageGet { on_result, .. } => on_result(Err(err)),
            Self::StorageKeys { on_result, .. } => on_result(Err(err)),
            Self::StorageEntries { on_result, .. } => on_result(Err(err)),
            _ => {}
        }
    }
}

struct Win32State {
    parent_hwnd: HWND,
    host_hwnd: Option<HWND>,
    environment: Option<ICoreWebView2Environment>,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
    destroyed: bool,
    devtools_enabled: bool,
    transparent: bool,
    latest_bounds: Option<WebViewBounds>,
    pending: VecDeque<QueuedWin32Cmd>,
    ephemeral_dir: Option<PathBuf>,
}

fn fail_creation(shared: &Rc<RefCell<Win32State>>, callbacks: &WebViewCallbacks, message: String) {
    let pending: Vec<QueuedWin32Cmd> = shared.borrow_mut().pending.drain(..).collect();
    for cmd in pending {
        cmd.fail_with(WebViewError::Unavailable(message.clone()));
    }
    (callbacks.on_load_state)(WebViewLoadEvent::Failed {
        url: String::new(),
        error: message,
    });
}

fn apply_background_color(controller: &ICoreWebView2Controller, transparent: bool) {
    if let Ok(ctrl2) = controller.cast::<ICoreWebView2Controller2>() {
        let color = if transparent {
            COREWEBVIEW2_COLOR {
                A: 0,
                R: 0,
                G: 0,
                B: 0,
            }
        } else {
            COREWEBVIEW2_COLOR {
                A: 255,
                R: 255,
                G: 255,
                B: 255,
            }
        };
        // SAFETY: live controller on UI thread.
        unsafe {
            let _ = ctrl2.SetDefaultBackgroundColor(color);
        }
    }
}

fn apply_bounds_live(host_hwnd: HWND, controller: &ICoreWebView2Controller, bounds: WebViewBounds) {
    let scale = if bounds.scale.is_finite() && bounds.scale > 0.0 {
        f64::from(bounds.scale)
    } else {
        1.0
    };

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
        // SAFETY: live controller and child HWND on UI thread.
        unsafe {
            let _ = controller.SetIsVisible(false);
            let _ = ShowWindow(host_hwnd, SW_HIDE);
        }
        return;
    }

    let vx = (f64::from(bounds.visible_rect.x) * scale).round() as i32;
    let vy = (f64::from(bounds.visible_rect.y) * scale).round() as i32;
    let vw = (f64::from(bounds.visible_rect.width.max(0.0)) * scale)
        .round()
        .max(1.0) as i32;
    let vh = (f64::from(bounds.visible_rect.height.max(0.0)) * scale)
        .round()
        .max(1.0) as i32;

    let dx = (f64::from(bounds.drawn_frame.x) * scale).round() as i32 - vx;
    let dy = (f64::from(bounds.drawn_frame.y) * scale).round() as i32 - vy;
    let dw = (f64::from(bounds.drawn_frame.width.max(0.0)) * scale)
        .round()
        .max(1.0) as i32;
    let dh = (f64::from(bounds.drawn_frame.height.max(0.0)) * scale)
        .round()
        .max(1.0) as i32;

    let rect = RECT {
        left: dx,
        top: dy,
        right: dx + dw,
        bottom: dy + dh,
    };

    // SAFETY: live host child HWND and WebView2 controller on UI thread.
    unsafe {
        let _ = SetWindowPos(
            host_hwnd,
            Some(HWND_TOP),
            vx,
            vy,
            vw,
            vh,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
        let _ = controller.SetBounds(rect);
        let _ = ShowWindow(host_hwnd, SW_SHOWNOACTIVATE);
        let _ = controller.SetIsVisible(true);
    }
}

fn finish_controller_setup(
    shared: &Rc<RefCell<Win32State>>,
    env: &ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
    config: WebViewConfig,
    callbacks: WebViewCallbacks,
) -> windows::core::Result<()> {
    // SAFETY: valid live controller on UI thread.
    let webview: ICoreWebView2 = unsafe { controller.CoreWebView2()? };

    // Configure settings.
    // SAFETY: valid live WebView2 settings on UI thread.
    unsafe {
        let settings = webview.Settings()?;
        settings.SetAreDevToolsEnabled(config.devtools)?;
        settings.SetAreDefaultContextMenusEnabled(config.context_menu)?;
        settings.SetIsWebMessageEnabled(true)?;
        settings.SetIsScriptEnabled(true)?;
        settings.SetIsStatusBarEnabled(false)?;

        if let Some(ua) = &config.user_agent
            && let Ok(settings2) = settings.cast::<ICoreWebView2Settings2>()
        {
            let wide_ua = HSTRING::from(ua.as_str());
            let _ = settings2.SetUserAgent(PCWSTR(wide_ua.as_ptr()));
        }
    }

    let transparent = shared.borrow().transparent;
    apply_background_color(&controller, transparent);

    // Inject Elegance IPC bridge and user document-start init scripts.
    // SAFETY: valid live WebView2 on UI thread.
    unsafe {
        let bridge = HSTRING::from(WEBVIEW2_IPC_BRIDGE_SCRIPT);
        let _ = webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(bridge.as_ptr()), None);
        for script in &config.init_scripts {
            let wide = HSTRING::from(script.as_str());
            let _ = webview.AddScriptToExecuteOnDocumentCreated(PCWSTR(wide.as_ptr()), None);
        }
    }

    // Register custom protocol handlers via WebResourceRequested.
    if !config.custom_protocols.is_empty() {
        for (scheme, _) in &config.custom_protocols {
            let filter = HSTRING::from(format!("{scheme}://*"));
            // SAFETY: valid live WebView2 on UI thread.
            unsafe {
                let _ = webview.AddWebResourceRequestedFilter(
                    PCWSTR(filter.as_ptr()),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                );
            }
        }

        let protocols: Vec<(String, CustomProtocolHandler)> = config.custom_protocols;
        let env_clone = env.clone();
        let mut token = 0_i64;
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args_opt| {
            let Some(args) = args_opt else {
                return Ok(());
            };
            // SAFETY: valid COM event args on UI thread.
            let request = unsafe { args.Request()? };
            let mut uri_pwstr = PWSTR::null();
            let mut method_pwstr = PWSTR::null();
            // SAFETY: COM out-parameters allocated with CoTaskMemAlloc.
            unsafe {
                request.Uri(&mut uri_pwstr)?;
                request.Method(&mut method_pwstr)?;
            }
            let url = take_pwstr(uri_pwstr);
            let method = take_pwstr(method_pwstr);

            let Some((scheme, _)) = url.split_once(':') else {
                return Ok(());
            };
            let scheme_lower = scheme.to_ascii_lowercase();
            let Some((_, cb)) = protocols.iter().find(|(s, _)| s == &scheme_lower) else {
                return Ok(());
            };

            let mut req_headers = Vec::new();
            // SAFETY: reading request headers iterator from live WebResourceRequested args.
            if let Ok(headers_obj) = unsafe { request.Headers() }
                && let Ok(iter) = unsafe { headers_obj.GetIterator() }
            {
                let mut has_current = BOOL(0);
                // SAFETY: iterating COM header collection.
                unsafe {
                    let _ = iter.HasCurrentHeader(&mut has_current);
                }
                while has_current.as_bool() {
                    let mut name_pw = PWSTR::null();
                    let mut value_pw = PWSTR::null();
                    // SAFETY: reading current header pair.
                    if unsafe { iter.GetCurrentHeader(&mut name_pw, &mut value_pw) }.is_ok() {
                        req_headers.push((take_pwstr(name_pw), take_pwstr(value_pw)));
                    }
                    let mut moved = BOOL(0);
                    // SAFETY: advancing COM iterator.
                    if unsafe { iter.MoveNext(&mut moved) }.is_err() || !moved.as_bool() {
                        break;
                    }
                    has_current = moved;
                }
            }

            let req = WebViewRequest {
                url,
                method,
                headers: req_headers,
                body: Vec::new(),
            };
            let resp: WebViewResponse = cb(&req);
            let mut header_lines = format!(
                "Content-Type: {}",
                sanitize_header_fragment(&resp.content_type)
            );
            for (k, v) in &resp.headers {
                let k = sanitize_header_fragment(k);
                let v = sanitize_header_fragment(v);
                if !k.is_empty() {
                    header_lines.push_str("\r\n");
                    header_lines.push_str(&k);
                    header_lines.push_str(": ");
                    header_lines.push_str(&v);
                }
            }
            let reason = HSTRING::from(http_reason_phrase(resp.status));
            let headers_wide = HSTRING::from(header_lines);
            if let Ok(stream) = bytes_to_stream(&resp.body) {
                // SAFETY: valid COM environment and stream on UI thread.
                if let Ok(com_resp) = unsafe {
                    env_clone.CreateWebResourceResponse(
                        &stream,
                        i32::from(resp.status),
                        PCWSTR(reason.as_ptr()),
                        PCWSTR(headers_wide.as_ptr()),
                    )
                } {
                    // SAFETY: attaching response to live WebResourceRequested args.
                    unsafe {
                        let _ = args.SetResponse(&com_resp);
                    }
                }
            }
            Ok(())
        }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_WebResourceRequested(&handler, &mut token);
        }
    }

    // NavigationStarting -> on_navigate + Started + loading/progress.
    {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler = NavigationStartingEventHandler::create(Box::new(move |_, args_opt| {
            let Some(args) = args_opt else {
                return Ok(());
            };
            let mut uri_pwstr = PWSTR::null();
            let mut is_user = BOOL(0);
            // SAFETY: reading COM NavigationStarting args.
            unsafe {
                args.Uri(&mut uri_pwstr)?;
                let _ = args.IsUserInitiated(&mut is_user);
            }
            let url = take_pwstr(uri_pwstr);
            let decision = (cb.on_navigate)(&NavigationDecisionRequest {
                url: url.clone(),
                is_main_frame: true,
                is_user_initiated: is_user.as_bool(),
            });
            match decision {
                NavigationDecision::Allow => {
                    (cb.on_loading_change)(true);
                    (cb.on_progress_change)(0.1);
                    (cb.on_load_state)(WebViewLoadEvent::Started { url });
                }
                NavigationDecision::Cancel | NavigationDecision::OpenExternal => {
                    // SAFETY: cancelling navigation on live args (`OpenExternal` was already
                    // dispatched by the view layer callback wrapper).
                    unsafe {
                        let _ = args.SetCancel(true);
                    }
                }
            }
            Ok(())
        }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_NavigationStarting(&handler, &mut token);
        }
    }

    // ContentLoading -> Committed + progress 0.5.
    {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler = ContentLoadingEventHandler::create(Box::new(move |sender_opt, _| {
            let url = sender_opt
                .and_then(|wv| {
                    let mut pw = PWSTR::null();
                    // SAFETY: reading Source from live sender.
                    unsafe { wv.Source(&mut pw).ok()? };
                    Some(take_pwstr(pw))
                })
                .unwrap_or_default();
            (cb.on_progress_change)(0.5);
            (cb.on_load_state)(WebViewLoadEvent::Committed { url });
            Ok(())
        }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_ContentLoading(&handler, &mut token);
        }
    }

    // NavigationCompleted -> Finished / Failed + loading false + history + url.
    {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler =
            NavigationCompletedEventHandler::create(Box::new(move |sender_opt, args_opt| {
                let mut is_success = BOOL(1);
                let mut err_status = Default::default();
                if let Some(args) = &args_opt {
                    // SAFETY: reading NavigationCompleted args.
                    unsafe {
                        let _ = args.IsSuccess(&mut is_success);
                        let _ = args.WebErrorStatus(&mut err_status);
                    }
                }
                let url = sender_opt
                    .as_ref()
                    .and_then(|wv| {
                        let mut pw = PWSTR::null();
                        // SAFETY: reading Source from live sender.
                        unsafe { wv.Source(&mut pw).ok()? };
                        Some(take_pwstr(pw))
                    })
                    .unwrap_or_default();

                if let Some(wv) = &sender_opt {
                    let mut back = BOOL(0);
                    let mut fwd = BOOL(0);
                    // SAFETY: reading CanGoBack / CanGoForward from live sender.
                    unsafe {
                        let _ = wv.CanGoBack(&mut back);
                        let _ = wv.CanGoForward(&mut fwd);
                    }
                    (cb.on_history_change)(back.as_bool(), fwd.as_bool());
                }

                (cb.on_url_change)(url.clone());
                (cb.on_loading_change)(false);

                if is_success.as_bool() {
                    (cb.on_progress_change)(1.0);
                    (cb.on_load_state)(WebViewLoadEvent::Finished { url });
                } else {
                    (cb.on_progress_change)(0.0);
                    (cb.on_load_state)(WebViewLoadEvent::Failed {
                        url,
                        error: format!("navigation failed (status {:?})", err_status),
                    });
                }
                Ok(())
            }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_NavigationCompleted(&handler, &mut token);
        }
    }

    // SourceChanged -> url signal update.
    {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler = SourceChangedEventHandler::create(Box::new(move |sender_opt, _| {
            if let Some(wv) = sender_opt {
                let mut pw = PWSTR::null();
                // SAFETY: reading Source from live sender.
                if unsafe { wv.Source(&mut pw) }.is_ok() {
                    (cb.on_url_change)(take_pwstr(pw));
                }
            }
            Ok(())
        }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_SourceChanged(&handler, &mut token);
        }
    }

    // HistoryChanged -> can_go_back / can_go_forward signals.
    {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler = HistoryChangedEventHandler::create(Box::new(move |sender_opt, _| {
            if let Some(wv) = sender_opt {
                let mut back = BOOL(0);
                let mut fwd = BOOL(0);
                // SAFETY: reading history flags from live sender.
                unsafe {
                    let _ = wv.CanGoBack(&mut back);
                    let _ = wv.CanGoForward(&mut fwd);
                }
                (cb.on_history_change)(back.as_bool(), fwd.as_bool());
            }
            Ok(())
        }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_HistoryChanged(&handler, &mut token);
        }
    }

    // DocumentTitleChanged -> title signal + callback.
    {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender_opt, _| {
            if let Some(wv) = sender_opt {
                let mut pw = PWSTR::null();
                // SAFETY: reading DocumentTitle from live sender.
                if unsafe { wv.DocumentTitle(&mut pw) }.is_ok() {
                    (cb.on_title_change)(take_pwstr(pw));
                }
            }
            Ok(())
        }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_DocumentTitleChanged(&handler, &mut token);
        }
    }

    // NewWindowRequested -> on_new_window policy.
    {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler =
            NewWindowRequestedEventHandler::create(Box::new(move |sender_opt, args_opt| {
                let Some(args) = args_opt else {
                    return Ok(());
                };
                let mut uri_pw = PWSTR::null();
                let mut is_user = BOOL(0);
                // SAFETY: reading NewWindowRequested args.
                unsafe {
                    args.Uri(&mut uri_pw)?;
                    let _ = args.IsUserInitiated(&mut is_user);
                }
                let url = take_pwstr(uri_pw);
                let decision = (cb.on_new_window)(&NewWindowRequest {
                    url: url.clone(),
                    is_user_initiated: is_user.as_bool(),
                });
                // Always mark handled so WebView2 does not spawn an unmanaged Edge popup window.
                // SAFETY: marking NewWindowRequested as handled.
                unsafe {
                    let _ = args.SetHandled(true);
                }
                if decision == NewWindowDecision::OpenInCurrent
                    && let Some(wv) = sender_opt
                    && validate_url(&url).is_ok()
                {
                    let wide = HSTRING::from(url);
                    // SAFETY: navigating current webview.
                    unsafe {
                        let _ = wv.Navigate(PCWSTR(wide.as_ptr()));
                    }
                }
                Ok(())
            }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_NewWindowRequested(&handler, &mut token);
        }
    }

    // WebMessageReceived -> JS -> Rust IPC (size-capped).
    {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args_opt| {
            let Some(args) = args_opt else {
                return Ok(());
            };
            let mut msg_pw = PWSTR::null();
            // SAFETY: reading string web message from COM args.
            let got = unsafe { args.TryGetWebMessageAsString(&mut msg_pw) };
            let payload = if got.is_ok() {
                take_pwstr(msg_pw)
            } else {
                let mut json_pw = PWSTR::null();
                // SAFETY: fallback to raw JSON message string.
                if unsafe { args.WebMessageAsJson(&mut json_pw) }.is_ok() {
                    take_pwstr(json_pw)
                } else {
                    return Ok(());
                }
            };
            if payload.len() <= MAX_IPC_BYTES {
                (cb.on_message)(&payload);
            }
            Ok(())
        }));
        // SAFETY: attaching handler to live WebView2.
        unsafe {
            let _ = webview.add_WebMessageReceived(&handler, &mut token);
        }
    }

    // DownloadStarting (ICoreWebView2_4) -> on_download policy.
    if let Ok(wv4) = webview.cast::<ICoreWebView2_4>() {
        let cb = callbacks.clone();
        let mut token = 0_i64;
        let handler = DownloadStartingEventHandler::create(Box::new(move |_, args_opt| {
            let Some(args) = args_opt else {
                return Ok(());
            };
            // SAFETY: reading download metadata from COM args.
            let op = unsafe { args.DownloadOperation()? };
            let mut uri_pw = PWSTR::null();
            let mut mime_pw = PWSTR::null();
            let mut path_pw = PWSTR::null();
            let mut total_bytes = 0_i64;
            unsafe {
                let _ = op.Uri(&mut uri_pw);
                let _ = op.MimeType(&mut mime_pw);
                let _ = args.ResultFilePath(&mut path_pw);
                let _ = op.TotalBytesToReceive(&mut total_bytes);
            }
            let url = take_pwstr(uri_pw);
            let mime = take_pwstr(mime_pw);
            let default_path = take_pwstr(path_pw);
            let suggested_filename = PathBuf::from(&default_path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or(default_path);

            let decision = (cb.on_download)(&DownloadRequest {
                url,
                suggested_filename,
                mime_type: (!mime.is_empty()).then_some(mime),
                total_bytes: u64::try_from(total_bytes).ok(),
            });

            match decision {
                DownloadDecision::Allow(dest) => {
                    let wide = HSTRING::from(dest.as_os_str());
                    // SAFETY: setting result path and suppressing default browser download UI.
                    unsafe {
                        let _ = args.SetResultFilePath(PCWSTR(wide.as_ptr()));
                        let _ = args.SetHandled(true);
                    }
                }
                DownloadDecision::Cancel => {
                    // SAFETY: cancelling download.
                    unsafe {
                        let _ = args.SetCancel(true);
                    }
                }
            }
            Ok(())
        }));
        // SAFETY: attaching download handler to live ICoreWebView2_4.
        unsafe {
            let _ = wv4.add_DownloadStarting(&handler, &mut token);
        }
    }

    // GotFocus / LostFocus -> FocusManager bridge.
    {
        let cb_got = callbacks.clone();
        let mut token_got = 0_i64;
        let got_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
            (cb_got.on_focus_change)(true);
            Ok(())
        }));
        let cb_lost = callbacks.clone();
        let mut token_lost = 0_i64;
        let lost_handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
            (cb_lost.on_focus_change)(false);
            Ok(())
        }));
        // SAFETY: attaching focus handlers to live controller.
        unsafe {
            let _ = controller.add_GotFocus(&got_handler, &mut token_got);
            let _ = controller.add_LostFocus(&lost_handler, &mut token_lost);
        }
    }

    // AcceleratorKeyPressed -> forward Escape to dismiss active modal popovers.
    {
        let cb_esc = callbacks.clone();
        let mut token = 0_i64;
        let esc_handler =
            AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args_opt| {
                let Some(args) = args_opt else {
                    return Ok(());
                };
                let mut kind = Default::default();
                let mut vkey = 0_u32;
                // SAFETY: reading accelerator key event args.
                unsafe {
                    let _ = args.KeyEventKind(&mut kind);
                    let _ = args.VirtualKey(&mut vkey);
                }
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && vkey == u32::from(VK_ESCAPE.0) {
                    (cb_esc.on_escape_key)();
                }
                Ok(())
            }));
        // SAFETY: attaching accelerator key handler to live controller.
        unsafe {
            let _ = controller.add_AcceleratorKeyPressed(&esc_handler, &mut token);
        }
    }

    // Store live controller & webview, apply latest bounds, initial source, and queued commands.
    let (host_hwnd, latest_bounds, pending) = {
        let mut state = shared.borrow_mut();
        state.controller = Some(controller.clone());
        state.webview = Some(webview.clone());
        let pending: Vec<QueuedWin32Cmd> = state.pending.drain(..).collect();
        (state.host_hwnd, state.latest_bounds, pending)
    };

    if let (Some(hwnd), Some(bounds)) = (host_hwnd, latest_bounds) {
        apply_bounds_live(hwnd, &controller, bounds);
    }

    let devtools = shared.borrow().devtools_enabled;
    let (pre_nav, post_nav): (Vec<_>, Vec<_>) = pending
        .into_iter()
        .partition(QueuedWin32Cmd::is_pre_navigation);

    // Flush queued cookie / data mutations before the first navigation so authenticated sessions
    // include pre-seeded cookies on the initial HTTP request.
    for cmd in pre_nav {
        execute_cmd(Some(env), &controller, &webview, devtools, cmd);
    }

    match config.initial_source {
        WebViewSource::Url(url) => execute_cmd(
            Some(env),
            &controller,
            &webview,
            devtools,
            QueuedWin32Cmd::LoadUrl(url),
        ),
        WebViewSource::Html { html, base_url } => execute_cmd(
            Some(env),
            &controller,
            &webview,
            devtools,
            QueuedWin32Cmd::LoadHtml { html, base_url },
        ),
        WebViewSource::Blank => {}
    }

    for cmd in post_nav {
        execute_cmd(Some(env), &controller, &webview, devtools, cmd);
    }

    Ok(())
}

fn execute_script_json(
    webview: &ICoreWebView2,
    script: &str,
    on_result: impl FnOnce(Result<String, WebViewError>) + 'static,
) {
    let wide = HSTRING::from(script);
    let cb_cell = Rc::new(RefCell::new(Some(on_result)));
    let cb_for_handler = cb_cell.clone();
    let handler = ExecuteScriptCompletedHandler::create(Box::new(move |hr, result_str| {
        if let Some(cb) = cb_for_handler.borrow_mut().take() {
            match hr {
                Ok(()) => cb(Ok(result_str)),
                Err(err) => cb(Err(WebViewError::ScriptFailed(err.to_string()))),
            }
        }
        Ok(())
    }));
    // SAFETY: executing JS with completion handler on live WebView2.
    if let Err(err) = unsafe { webview.ExecuteScript(PCWSTR(wide.as_ptr()), &handler) }
        && let Some(cb) = cb_cell.borrow_mut().take()
    {
        cb(Err(WebViewError::ScriptFailed(err.to_string())));
    }
}

fn execute_cmd(
    env: Option<&ICoreWebView2Environment>,
    controller: &ICoreWebView2Controller,
    webview: &ICoreWebView2,
    devtools_enabled: bool,
    cmd: QueuedWin32Cmd,
) {
    match cmd {
        QueuedWin32Cmd::LoadUrl(url) => {
            let wide = HSTRING::from(url);
            // SAFETY: navigating live WebView2 on UI thread.
            unsafe {
                let _ = webview.Navigate(PCWSTR(wide.as_ptr()));
            }
        }
        QueuedWin32Cmd::LoadUrlWithHeaders { url, headers } => {
            if headers.is_empty() {
                let wide = HSTRING::from(url);
                // SAFETY: navigating live WebView2 on UI thread.
                unsafe {
                    let _ = webview.Navigate(PCWSTR(wide.as_ptr()));
                }
                return;
            }
            if let Some(env) = env
                && let Ok(env2) = env.cast::<ICoreWebView2Environment2>()
                && let Ok(wv2) = webview.cast::<ICoreWebView2_2>()
            {
                let mut header_lines = String::new();
                for (i, (k, v)) in headers.iter().enumerate() {
                    if i > 0 {
                        header_lines.push_str("\r\n");
                    }
                    header_lines.push_str(&sanitize_header_fragment(k));
                    header_lines.push_str(": ");
                    header_lines.push_str(&sanitize_header_fragment(v));
                }
                let uri_w = HSTRING::from(url.as_str());
                let method_w = HSTRING::from("GET");
                let headers_w = HSTRING::from(header_lines);
                // SAFETY: creating and navigating with a WebResourceRequest on the UI thread.
                if let Ok(req) = unsafe {
                    env2.CreateWebResourceRequest(
                        PCWSTR(uri_w.as_ptr()),
                        PCWSTR(method_w.as_ptr()),
                        None,
                        PCWSTR(headers_w.as_ptr()),
                    )
                } {
                    unsafe {
                        let _ = wv2.NavigateWithWebResourceRequest(&req);
                    }
                    return;
                }
            }
            let wide = HSTRING::from(url);
            // SAFETY: fallback plain navigation when ICoreWebView2Environment2 is unavailable.
            unsafe {
                let _ = webview.Navigate(PCWSTR(wide.as_ptr()));
            }
        }
        QueuedWin32Cmd::LoadHtml { html, base_url } => {
            let full = html_with_optional_base(&html, base_url.as_deref());
            let wide = HSTRING::from(full);
            // SAFETY: navigating live WebView2 to inline HTML on UI thread.
            unsafe {
                let _ = webview.NavigateToString(PCWSTR(wide.as_ptr()));
            }
        }
        QueuedWin32Cmd::GoBack => unsafe {
            let _ = webview.GoBack();
        },
        QueuedWin32Cmd::GoForward => unsafe {
            let _ = webview.GoForward();
        },
        QueuedWin32Cmd::Reload => unsafe {
            let _ = webview.Reload();
        },
        QueuedWin32Cmd::Stop => unsafe {
            let _ = webview.Stop();
        },
        QueuedWin32Cmd::EvalJs(script) => {
            let wide = HSTRING::from(script);
            // SAFETY: executing JS on live WebView2.
            unsafe {
                let _ = webview.ExecuteScript(PCWSTR(wide.as_ptr()), None);
            }
        }
        QueuedWin32Cmd::EvalJsResult { script, on_result } => {
            execute_script_json(webview, &script, on_result);
        }
        QueuedWin32Cmd::PostMessage(payload) => {
            let wide = HSTRING::from(payload);
            // SAFETY: posting string web message to live WebView2.
            unsafe {
                let _ = webview.PostWebMessageAsString(PCWSTR(wide.as_ptr()));
            }
        }
        QueuedWin32Cmd::SetZoom(factor) => unsafe {
            let _ = controller.SetZoomFactor(clamp_zoom(factor));
        },
        QueuedWin32Cmd::OpenDevtools => {
            if devtools_enabled {
                // SAFETY: opening DevTools on live WebView2.
                unsafe {
                    let _ = webview.OpenDevToolsWindow();
                }
            }
        }
        QueuedWin32Cmd::ClearData(kinds) => {
            let mut flags = COREWEBVIEW2_BROWSING_DATA_KINDS(0);
            if kinds.contains(WebViewDataKinds::COOKIES) {
                flags |= COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES;
            }
            if kinds.contains(WebViewDataKinds::CACHE) {
                flags |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE;
            }
            if kinds.contains(WebViewDataKinds::STORAGE) {
                flags |= COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE;
            }
            if flags.0 != 0
                && let Ok(wv13) = webview.cast::<ICoreWebView2_13>()
                && let Ok(profile) = unsafe { wv13.Profile() }
                && let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>()
            {
                let done = ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(())));
                // SAFETY: clearing selected browsing data categories on live profile.
                unsafe {
                    let _ = profile2.ClearBrowsingData(flags, &done);
                }
            }
        }
        QueuedWin32Cmd::GetCookies { url, on_result } => {
            let Ok(wv2) = webview.cast::<ICoreWebView2_2>() else {
                on_result(Err(WebViewError::Unsupported(
                    "ICoreWebView2_2 cookie manager is unavailable".to_owned(),
                )));
                return;
            };
            // SAFETY: obtaining cookie manager from live ICoreWebView2_2 on UI thread.
            let Ok(mgr) = (unsafe { wv2.CookieManager() }) else {
                on_result(Err(WebViewError::Platform(
                    "failed to obtain WebView2 CookieManager".to_owned(),
                )));
                return;
            };

            let cb_cell = Rc::new(RefCell::new(Some(on_result)));
            let cb_for_handler = cb_cell.clone();
            let handler = GetCookiesCompletedHandler::create(Box::new(move |hr, list_opt| {
                let Some(cb) = cb_for_handler.borrow_mut().take() else {
                    return Ok(());
                };
                if let Err(err) = hr {
                    cb(Err(WebViewError::Platform(err.to_string())));
                    return Ok(());
                }
                let mut cookies = Vec::new();
                if let Some(list) = list_opt {
                    let mut count = 0_u32;
                    // SAFETY: reading cookie list count on UI thread.
                    if unsafe { list.Count(&mut count) }.is_ok() {
                        for idx in 0..count {
                            // SAFETY: reading cookie at valid index `idx < count`.
                            if let Ok(item) = unsafe { list.GetValueAtIndex(idx) } {
                                let mut name_pw = PWSTR::null();
                                let mut value_pw = PWSTR::null();
                                let mut domain_pw = PWSTR::null();
                                let mut path_pw = PWSTR::null();
                                let mut is_session = BOOL(1);
                                let mut expires_f64 = 0.0_f64;
                                let mut is_http_only = BOOL(0);
                                let mut is_secure = BOOL(0);
                                let mut same_site_raw = COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX;
                                unsafe {
                                    let _ = item.Name(&mut name_pw);
                                    let _ = item.Value(&mut value_pw);
                                    let _ = item.Domain(&mut domain_pw);
                                    let _ = item.Path(&mut path_pw);
                                    let _ = item.IsSession(&mut is_session);
                                    let _ = item.Expires(&mut expires_f64);
                                    let _ = item.IsHttpOnly(&mut is_http_only);
                                    let _ = item.IsSecure(&mut is_secure);
                                    let _ = item.SameSite(&mut same_site_raw);
                                }
                                let same_site = match same_site_raw {
                                    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE => CookieSameSite::None,
                                    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT => {
                                        CookieSameSite::Strict
                                    }
                                    _ => CookieSameSite::Lax,
                                };
                                let expires = if is_session.as_bool() || !expires_f64.is_finite() {
                                    None
                                } else {
                                    Some(expires_f64.round() as i64)
                                };
                                cookies.push(WebViewCookie {
                                    name: take_pwstr(name_pw),
                                    value: take_pwstr(value_pw),
                                    domain: take_pwstr(domain_pw),
                                    path: take_pwstr(path_pw),
                                    expires,
                                    http_only: is_http_only.as_bool(),
                                    secure: is_secure.as_bool(),
                                    same_site,
                                });
                            }
                        }
                    }
                }
                cb(Ok(cookies));
                Ok(())
            }));

            let uri_wide = url.as_deref().map(HSTRING::from);
            let uri_ptr = uri_wide
                .as_ref()
                .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
            // SAFETY: querying cookies on live CookieManager on UI thread.
            if let Err(err) = unsafe { mgr.GetCookies(uri_ptr, &handler) }
                && let Some(cb) = cb_cell.borrow_mut().take()
            {
                cb(Err(WebViewError::Platform(err.to_string())));
            }
        }
        QueuedWin32Cmd::SetCookie(cookie) => {
            if let Ok(wv2) = webview.cast::<ICoreWebView2_2>()
                && let Ok(mgr) = unsafe { wv2.CookieManager() }
            {
                let name_w = HSTRING::from(cookie.name.as_str());
                let val_w = HSTRING::from(cookie.value.as_str());
                let domain_w = HSTRING::from(cookie.domain.as_str());
                let path_w = HSTRING::from(cookie.path.as_str());
                // SAFETY: creating and inserting a WebView2 cookie on the UI thread.
                if let Ok(com_cookie) = unsafe {
                    mgr.CreateCookie(
                        PCWSTR(name_w.as_ptr()),
                        PCWSTR(val_w.as_ptr()),
                        PCWSTR(domain_w.as_ptr()),
                        PCWSTR(path_w.as_ptr()),
                    )
                } {
                    let same_site = match cookie.same_site {
                        CookieSameSite::None => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
                        CookieSameSite::Lax => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX,
                        CookieSameSite::Strict => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
                    };
                    unsafe {
                        if let Some(expires) = cookie.expires {
                            let _ = com_cookie.SetExpires(expires as f64);
                        }
                        let _ = com_cookie.SetIsHttpOnly(cookie.http_only);
                        let _ = com_cookie.SetIsSecure(cookie.secure);
                        let _ = com_cookie.SetSameSite(same_site);
                        let _ = mgr.AddOrUpdateCookie(&com_cookie);
                    }
                }
            }
        }
        QueuedWin32Cmd::DeleteCookie { name, domain, path } => {
            if let Ok(wv2) = webview.cast::<ICoreWebView2_2>()
                && let Ok(mgr) = unsafe { wv2.CookieManager() }
            {
                let name_w = HSTRING::from(name.as_str());
                let domain_w = HSTRING::from(domain.as_str());
                let path_w = HSTRING::from(path.as_str());
                // SAFETY: deleting cookies matching name/domain/path on UI thread.
                unsafe {
                    let _ = mgr.DeleteCookiesWithDomainAndPath(
                        PCWSTR(name_w.as_ptr()),
                        PCWSTR(domain_w.as_ptr()),
                        PCWSTR(path_w.as_ptr()),
                    );
                }
            }
        }
        QueuedWin32Cmd::ClearCookies => {
            if let Ok(wv2) = webview.cast::<ICoreWebView2_2>()
                && let Ok(mgr) = unsafe { wv2.CookieManager() }
            {
                // SAFETY: clearing all cookies for the active WebView2 profile.
                unsafe {
                    let _ = mgr.DeleteAllCookies();
                }
            }
        }
        QueuedWin32Cmd::StorageGet {
            kind,
            key,
            on_result,
        } => {
            let script = storage_get_script(kind, &key);
            execute_script_json(webview, &script, move |res| {
                on_result(res.and_then(|json| parse_json_optional_string(&json)));
            });
        }
        QueuedWin32Cmd::StorageSet { kind, key, value } => {
            let script = storage_set_script(kind, &key, &value);
            let wide = HSTRING::from(script);
            // SAFETY: executing JSON-escaped storage setItem script on live WebView2.
            unsafe {
                let _ = webview.ExecuteScript(PCWSTR(wide.as_ptr()), None);
            }
        }
        QueuedWin32Cmd::StorageRemove { kind, key } => {
            let script = storage_remove_script(kind, &key);
            let wide = HSTRING::from(script);
            // SAFETY: executing JSON-escaped storage removeItem script on live WebView2.
            unsafe {
                let _ = webview.ExecuteScript(PCWSTR(wide.as_ptr()), None);
            }
        }
        QueuedWin32Cmd::StorageKeys { kind, on_result } => {
            let script = storage_keys_script(kind);
            execute_script_json(webview, &script, move |res| {
                on_result(res.and_then(|json| parse_json_string_array(&json)));
            });
        }
        QueuedWin32Cmd::StorageEntries { kind, on_result } => {
            let script = storage_entries_script(kind);
            execute_script_json(webview, &script, move |res| {
                on_result(res.and_then(|json| parse_json_string_pairs(&json)));
            });
        }
        QueuedWin32Cmd::StorageClear(kind) => {
            let script = storage_clear_script(kind);
            let wide = HSTRING::from(script);
            // SAFETY: executing storage clear script on live WebView2.
            unsafe {
                let _ = webview.ExecuteScript(PCWSTR(wide.as_ptr()), None);
            }
        }
        QueuedWin32Cmd::Focus => unsafe {
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        },
    }
}

struct Win32WebViewInstance {
    shared: Rc<RefCell<Win32State>>,
}

impl Win32WebViewInstance {
    fn send(&self, cmd: QueuedWin32Cmd) {
        let live = {
            let mut state = self.shared.borrow_mut();
            if state.destroyed {
                drop(state);
                cmd.fail_with(WebViewError::Detached);
                return;
            }
            match (&state.controller, &state.webview) {
                (Some(ctrl), Some(wv)) => Some((
                    state.environment.clone(),
                    ctrl.clone(),
                    wv.clone(),
                    state.devtools_enabled,
                )),
                _ => {
                    if state.pending.len() >= MAX_PENDING_WIN32_COMMANDS {
                        let dropped = state.pending.pop_front();
                        drop(state);
                        if let Some(dropped) = dropped {
                            dropped.fail_with(WebViewError::Detached);
                        }
                        self.shared.borrow_mut().pending.push_back(cmd);
                    } else {
                        state.pending.push_back(cmd);
                    }
                    return;
                }
            }
        };

        if let Some((env, ctrl, wv, devtools)) = live {
            execute_cmd(env.as_ref(), &ctrl, &wv, devtools, cmd);
        }
    }
}

impl WebViewInstance for Win32WebViewInstance {
    fn set_bounds(&self, bounds: WebViewBounds) {
        let live = {
            let mut state = self.shared.borrow_mut();
            if state.destroyed {
                return;
            }
            state.latest_bounds = Some(bounds);
            match (state.host_hwnd, &state.controller) {
                (Some(hwnd), Some(ctrl)) => Some((hwnd, ctrl.clone())),
                _ => None,
            }
        };

        if let Some((hwnd, ctrl)) = live {
            apply_bounds_live(hwnd, &ctrl, bounds);
        }
    }

    fn set_transparent(&self, transparent: bool) {
        let ctrl = {
            let mut state = self.shared.borrow_mut();
            if state.destroyed {
                return;
            }
            state.transparent = transparent;
            state.controller.clone()
        };
        if let Some(ctrl) = ctrl {
            apply_background_color(&ctrl, transparent);
        }
    }

    fn load_url(&self, url: &str) {
        self.send(QueuedWin32Cmd::LoadUrl(url.to_owned()));
    }

    fn load_url_with_headers(&self, url: &str, headers: &[(String, String)]) {
        self.send(QueuedWin32Cmd::LoadUrlWithHeaders {
            url: url.to_owned(),
            headers: headers.to_vec(),
        });
    }

    fn load_html(&self, html: &str, base_url: Option<&str>) {
        self.send(QueuedWin32Cmd::LoadHtml {
            html: html.to_owned(),
            base_url: base_url.map(str::to_owned),
        });
    }

    fn go_back(&self) {
        self.send(QueuedWin32Cmd::GoBack);
    }

    fn go_forward(&self) {
        self.send(QueuedWin32Cmd::GoForward);
    }

    fn reload(&self) {
        self.send(QueuedWin32Cmd::Reload);
    }

    fn stop(&self) {
        self.send(QueuedWin32Cmd::Stop);
    }

    fn eval_js(&self, script: &str) {
        self.send(QueuedWin32Cmd::EvalJs(script.to_owned()));
    }

    fn eval_js_result(&self, script: &str, on_result: EvalResultCallback) {
        self.send(QueuedWin32Cmd::EvalJsResult {
            script: script.to_owned(),
            on_result,
        });
    }

    fn post_message(&self, payload: &str) {
        self.send(QueuedWin32Cmd::PostMessage(payload.to_owned()));
    }

    fn set_zoom(&self, factor: f64) {
        self.send(QueuedWin32Cmd::SetZoom(factor));
    }

    fn open_devtools(&self) {
        self.send(QueuedWin32Cmd::OpenDevtools);
    }

    fn clear_data(&self, kinds: WebViewDataKinds) {
        self.send(QueuedWin32Cmd::ClearData(kinds));
    }

    fn get_cookies(&self, url: Option<&str>, on_result: CookiesCallback) {
        self.send(QueuedWin32Cmd::GetCookies {
            url: url.map(str::to_owned),
            on_result,
        });
    }

    fn set_cookie(&self, cookie: &WebViewCookie) {
        self.send(QueuedWin32Cmd::SetCookie(cookie.clone()));
    }

    fn delete_cookie(&self, name: &str, domain: &str, path: &str) {
        self.send(QueuedWin32Cmd::DeleteCookie {
            name: name.to_owned(),
            domain: domain.to_owned(),
            path: path.to_owned(),
        });
    }

    fn clear_cookies(&self) {
        self.send(QueuedWin32Cmd::ClearCookies);
    }

    fn storage_get(&self, kind: WebStorageKind, key: &str, on_result: StorageGetCallback) {
        self.send(QueuedWin32Cmd::StorageGet {
            kind,
            key: key.to_owned(),
            on_result,
        });
    }

    fn storage_set(&self, kind: WebStorageKind, key: &str, value: &str) {
        self.send(QueuedWin32Cmd::StorageSet {
            kind,
            key: key.to_owned(),
            value: value.to_owned(),
        });
    }

    fn storage_remove(&self, kind: WebStorageKind, key: &str) {
        self.send(QueuedWin32Cmd::StorageRemove {
            kind,
            key: key.to_owned(),
        });
    }

    fn storage_keys(&self, kind: WebStorageKind, on_result: StorageKeysCallback) {
        self.send(QueuedWin32Cmd::StorageKeys { kind, on_result });
    }

    fn storage_entries(&self, kind: WebStorageKind, on_result: StorageEntriesCallback) {
        self.send(QueuedWin32Cmd::StorageEntries { kind, on_result });
    }

    fn storage_clear(&self, kind: WebStorageKind) {
        self.send(QueuedWin32Cmd::StorageClear(kind));
    }

    fn focus(&self) {
        self.send(QueuedWin32Cmd::Focus);
    }

    fn blur(&self) {
        let (parent_hwnd, host_hwnd) = {
            let state = self.shared.borrow();
            if state.destroyed {
                return;
            }
            (state.parent_hwnd, state.host_hwnd)
        };
        if let Some(host_hwnd) = host_hwnd {
            // Return Win32 keyboard focus to the parent Elegance window only if focus is currently
            // inside this webview's child HWND hierarchy.
            // SAFETY: Win32 focus query and restoration on the UI thread.
            unsafe {
                let focused = GetFocus();
                if focused == host_hwnd || IsChild(host_hwnd, focused).as_bool() {
                    let _ = SetFocus(Some(parent_hwnd));
                }
            }
        }
    }

    fn destroy(&self) {
        let (controller, host_hwnd, pending, ephemeral_dir) = {
            let mut state = self.shared.borrow_mut();
            if state.destroyed {
                return;
            }
            state.destroyed = true;
            state.webview = None;
            state.environment = None;
            let controller = state.controller.take();
            let host_hwnd = state.host_hwnd.take();
            let pending: Vec<QueuedWin32Cmd> = state.pending.drain(..).collect();
            let ephemeral_dir = state.ephemeral_dir.take();
            (controller, host_hwnd, pending, ephemeral_dir)
        };

        for cmd in pending {
            cmd.fail_with(WebViewError::Detached);
        }

        if let Some(ctrl) = controller {
            // SAFETY: closing live WebView2 controller on UI thread before destroying host HWND.
            unsafe {
                let _ = ctrl.Close();
            }
        }

        if let Some(hwnd) = host_hwnd {
            // SAFETY: destroying our child host HWND on UI thread.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }

        if let Some(dir) = ephemeral_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl Drop for Win32WebViewInstance {
    fn drop(&mut self) {
        self.destroy();
    }
}
