//! Objective-C delegates and handlers for the macOS `WKWebView` backend:
//! `WKNavigationDelegate`, `WKUIDelegate`, `WKScriptMessageHandler`, `WKDownloadDelegate`,
//! `WKURLSchemeHandler`, and KVO property observation.

use super::{KVO_CONTEXT, MacOsState, sanitize_header_fragment};
use crate::webview::{
    CustomProtocolHandler, DownloadDecision, DownloadRequest, MAX_IPC_BYTES, NavigationDecision,
    NavigationDecisionRequest, NewWindowDecision, NewWindowRequest, WebViewLoadEvent,
    WebViewRequest, WebViewResponse, validate_url,
};
use block2::Block;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_foundation::{
    NSCopying, NSData, NSDictionary, NSError, NSHTTPURLResponse, NSMutableDictionary, NSString,
    NSURL, NSURLRequest, NSURLResponse, ns_string,
};
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::{Rc, Weak};

const WK_NAVIGATION_ACTION_POLICY_CANCEL: isize = 0;
const WK_NAVIGATION_ACTION_POLICY_ALLOW: isize = 1;
const WK_NAVIGATION_ACTION_POLICY_DOWNLOAD: isize = 2;

const WK_NAVIGATION_RESPONSE_POLICY_CANCEL: isize = 0;
const WK_NAVIGATION_RESPONSE_POLICY_ALLOW: isize = 1;
const WK_NAVIGATION_RESPONSE_POLICY_DOWNLOAD: isize = 2;

/// `WKNavigationTypeOther = -1` (programmatic loads).
const WK_NAVIGATION_TYPE_OTHER: isize = -1;
/// `NSURLErrorCancelled = -999`.
const NS_URL_ERROR_CANCELLED: isize = -999;
/// `WebKitErrorFrameLoadInterruptedByPolicyChange = 102`.
const WEBKIT_ERROR_INTERRUPTED_BY_POLICY: isize = 102;

pub(super) struct DelegateIvars {
    pub(super) state: RefCell<Weak<MacOsState>>,
}

define_class!(
    /// Main-thread delegate implementing `WKNavigationDelegate`, `WKUIDelegate`,
    /// `WKScriptMessageHandler`, `WKDownloadDelegate`, and KVO observation.
    // SAFETY: `NSObject` has no subclassing invariants; this object only holds a `Weak` to state.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ElgWebViewDelegate"]
    #[ivars = DelegateIvars]
    pub(super) struct ElgWebViewDelegate;

    impl ElgWebViewDelegate {
        // ---- WKNavigationDelegate ----

        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_navigation_action(
            &self,
            _webview: &AnyObject,
            action: &AnyObject,
            handler: &Block<dyn Fn(isize)>,
        ) {
            let Some(state) = self.live_state() else {
                handler.call((WK_NAVIGATION_ACTION_POLICY_CANCEL,));
                return;
            };

            // SAFETY: reading properties of `WKNavigationAction` on the main thread.
            let (url, has_target_frame, is_main_frame, is_user_initiated, should_download) =
                unsafe {
                    let request: Option<Retained<NSURLRequest>> = msg_send![action, request];
                    let url = request
                        .as_deref()
                        .and_then(|req| req.URL())
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string())
                        .unwrap_or_default();

                    let target: Option<Retained<AnyObject>> = msg_send![action, targetFrame];
                    let has_target = target.is_some();
                    let is_main = match target {
                        Some(frame) => {
                            let main: Bool = msg_send![&frame, isMainFrame];
                            main.as_bool()
                        }
                        None => true,
                    };

                    let nav_type: isize = msg_send![action, navigationType];
                    let is_user = nav_type != WK_NAVIGATION_TYPE_OTHER;

                    let supports_dl: Bool =
                        msg_send![action, respondsToSelector: sel!(shouldPerformDownload)];
                    let should_dl = if supports_dl.as_bool() {
                        let dl: Bool = msg_send![action, shouldPerformDownload];
                        dl.as_bool()
                    } else {
                        false
                    };

                    (url, has_target, is_main, is_user, should_dl)
                };

            if should_download && AnyClass::get(c"WKDownload").is_some() {
                handler.call((WK_NAVIGATION_ACTION_POLICY_DOWNLOAD,));
                return;
            }

            // `<a target="_blank">` fires here with `targetFrame == nil` before WebKit invokes
            // `WKUIDelegate`'s `createWebViewWithConfiguration:`. Allow so `on_new_window` owns
            // the decision without double-firing `on_navigate`.
            if !has_target_frame {
                handler.call((WK_NAVIGATION_ACTION_POLICY_ALLOW,));
                return;
            }

            let decision = (state.callbacks.on_navigate)(&NavigationDecisionRequest {
                url,
                is_main_frame,
                is_user_initiated,
            });

            match decision {
                NavigationDecision::Allow => handler.call((WK_NAVIGATION_ACTION_POLICY_ALLOW,)),
                // `OpenExternal` was already dispatched by the view layer wrapper.
                NavigationDecision::Cancel | NavigationDecision::OpenExternal => {
                    handler.call((WK_NAVIGATION_ACTION_POLICY_CANCEL,));
                }
            }
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_navigation_response(
            &self,
            _webview: &AnyObject,
            response: &AnyObject,
            handler: &Block<dyn Fn(isize)>,
        ) {
            if self.live_state().is_none() {
                handler.call((WK_NAVIGATION_RESPONSE_POLICY_CANCEL,));
                return;
            }

            // SAFETY: reading `canShowMIMEType` on `WKNavigationResponse`.
            let can_show: Bool = unsafe { msg_send![response, canShowMIMEType] };
            if !can_show.as_bool() && AnyClass::get(c"WKDownload").is_some() {
                handler.call((WK_NAVIGATION_RESPONSE_POLICY_DOWNLOAD,));
            } else {
                handler.call((WK_NAVIGATION_RESPONSE_POLICY_ALLOW,));
            }
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start_provisional(&self, webview: &AnyObject, _navigation: *mut AnyObject) {
            let Some(state) = self.live_state() else {
                return;
            };
            let url = current_url_of(webview);
            (state.callbacks.on_loading_change)(true);
            (state.callbacks.on_load_state)(WebViewLoadEvent::Started { url });
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, webview: &AnyObject, _navigation: *mut AnyObject) {
            let Some(state) = self.live_state() else {
                return;
            };
            let url = current_url_of(webview);
            emit_history(&state, webview);
            (state.callbacks.on_load_state)(WebViewLoadEvent::Committed { url });
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, webview: &AnyObject, _navigation: *mut AnyObject) {
            let Some(state) = self.live_state() else {
                return;
            };
            let url = current_url_of(webview);
            let title = current_title_of(webview);
            emit_history(&state, webview);
            (state.callbacks.on_url_change)(url.clone());
            if !title.is_empty() {
                (state.callbacks.on_title_change)(title);
            }
            (state.callbacks.on_loading_change)(false);
            (state.callbacks.on_progress_change)(1.0);
            (state.callbacks.on_load_state)(WebViewLoadEvent::Finished { url });
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            webview: &AnyObject,
            _navigation: *mut AnyObject,
            error: &NSError,
        ) {
            self.handle_navigation_error(webview, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(
            &self,
            webview: &AnyObject,
            _navigation: *mut AnyObject,
            error: &NSError,
        ) {
            self.handle_navigation_error(webview, error);
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_did_become_download(
            &self,
            _webview: &AnyObject,
            _action: &AnyObject,
            download: &AnyObject,
        ) {
            self.attach_download(download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_did_become_download(
            &self,
            _webview: &AnyObject,
            _response: &AnyObject,
            download: &AnyObject,
        ) {
            self.attach_download(download);
        }

        // ---- WKUIDelegate ----

        #[unsafe(method(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            webview: &AnyObject,
            _config: &AnyObject,
            action: &AnyObject,
            _features: &AnyObject,
        ) -> *mut AnyObject {
            let Some(state) = self.live_state() else {
                return std::ptr::null_mut();
            };

            // SAFETY: reading `WKNavigationAction` properties on the main thread.
            let (request, url, is_user_initiated) = unsafe {
                let request: Option<Retained<NSURLRequest>> = msg_send![action, request];
                let url = request
                    .as_deref()
                    .and_then(|req| req.URL())
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let nav_type: isize = msg_send![action, navigationType];
                (request, url, nav_type != WK_NAVIGATION_TYPE_OTHER)
            };

            let decision = (state.callbacks.on_new_window)(&NewWindowRequest {
                url: url.clone(),
                is_user_initiated,
            });

            if decision == NewWindowDecision::OpenInCurrent && validate_url(&url).is_ok() {
                if let Some(req) = request {
                    // SAFETY: loading `NSURLRequest` on live `WKWebView` on the main thread.
                    unsafe {
                        let _: Option<Retained<AnyObject>> = msg_send![webview, loadRequest: &*req];
                    }
                } else if let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(&url)) {
                    let req = NSURLRequest::requestWithURL(&ns_url);
                    // SAFETY: loading `NSURLRequest` on live `WKWebView` on the main thread.
                    unsafe {
                        let _: Option<Retained<AnyObject>> = msg_send![webview, loadRequest: &*req];
                    }
                }
            }

            // Never spawn an unmanaged Cocoa popup window.
            std::ptr::null_mut()
        }

        // ---- WKScriptMessageHandler ----

        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive_script_message(&self, _controller: &AnyObject, message: &AnyObject) {
            let Some(state) = self.live_state() else {
                return;
            };

            // SAFETY: reading `[WKScriptMessage body]` on the main thread.
            let body: Option<Retained<AnyObject>> = unsafe { msg_send![message, body] };
            let Some(body) = body else {
                return;
            };

            let payload = if let Ok(ns_str) = body.downcast::<NSString>() {
                ns_str.to_string()
            } else {
                return;
            };

            if payload.len() <= MAX_IPC_BYTES {
                (state.callbacks.on_message)(&payload);
            }
        }

        // ---- WKDownloadDelegate ----

        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn download_decide_destination(
            &self,
            _download: &AnyObject,
            response: &NSURLResponse,
            suggested_filename: &NSString,
            handler: &Block<dyn Fn(*const NSURL)>,
        ) {
            let Some(state) = self.live_state() else {
                handler.call((std::ptr::null(),));
                return;
            };

            let url = response
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let mime_type = response
                .MIMEType()
                .map(|m| m.to_string())
                .filter(|m| !m.is_empty());
            let expected = response.expectedContentLength();
            let total_bytes = u64::try_from(expected).ok();

            let decision = (state.callbacks.on_download)(&DownloadRequest {
                url,
                suggested_filename: suggested_filename.to_string(),
                mime_type,
                total_bytes,
            });

            match decision {
                DownloadDecision::Allow(dest) => {
                    let dest_str = NSString::from_str(&dest.to_string_lossy());
                    let file_url = NSURL::fileURLWithPath(&dest_str);
                    handler.call((Retained::as_ptr(&file_url),));
                }
                DownloadDecision::Cancel => {
                    handler.call((std::ptr::null(),));
                }
            }
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_did_finish(&self, download: &AnyObject) {
            self.release_download(download);
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_did_fail(
            &self,
            download: &AnyObject,
            _error: &NSError,
            _resume_data: *mut NSData,
        ) {
            self.release_download(download);
        }

        // ---- KVO Observer ----

        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            key_path: Option<&NSString>,
            object: Option<&AnyObject>,
            change: Option<&NSDictionary<NSString, AnyObject>>,
            context: *mut c_void,
        ) {
            if context != (&raw const KVO_CONTEXT as *mut c_void) {
                // SAFETY: forwarding unrelated KVO notifications to `NSObject`.
                unsafe {
                    let _: () = msg_send![
                        super(self),
                        observeValueForKeyPath: key_path,
                        ofObject: object,
                        change: change,
                        context: context
                    ];
                }
                return;
            }

            let Some(state) = self.live_state() else {
                return;
            };
            let (Some(key_path), Some(webview)) = (key_path, object) else {
                return;
            };

            match key_path.to_string().as_str() {
                "title" => {
                    (state.callbacks.on_title_change)(current_title_of(webview));
                }
                "URL" => {
                    (state.callbacks.on_url_change)(current_url_of(webview));
                }
                "estimatedProgress" => {
                    // SAFETY: reading `estimatedProgress` (`double`) on live `WKWebView`.
                    let progress: f64 = unsafe { msg_send![webview, estimatedProgress] };
                    (state.callbacks.on_progress_change)(progress as f32);
                }
                "loading" => {
                    // SAFETY: reading `isLoading` (`BOOL`) on live `WKWebView`.
                    let loading: Bool = unsafe { msg_send![webview, isLoading] };
                    (state.callbacks.on_loading_change)(loading.as_bool());
                }
                "canGoBack" | "canGoForward" => {
                    emit_history(&state, webview);
                }
                _ => {}
            }
        }
    }

    unsafe impl NSObjectProtocol for ElgWebViewDelegate {}
);

impl ElgWebViewDelegate {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars {
            state: RefCell::new(Weak::new()),
        });
        // SAFETY: standard `NSObject` init with initialized ivars.
        unsafe { msg_send![super(this), init] }
    }

    fn live_state(&self) -> Option<Rc<MacOsState>> {
        let state = self.ivars().state.borrow().upgrade()?;
        if state.destroyed.get() {
            return None;
        }
        Some(state)
    }

    fn handle_navigation_error(&self, webview: &AnyObject, error: &NSError) {
        let Some(state) = self.live_state() else {
            return;
        };

        let domain = error.domain().to_string();
        let code = error.code();

        // Intentional cancellations (e.g., `stop()`, superseded navigation, or policy cancel)
        // stop the loading indicator without reporting a hard load error.
        if (domain == "NSURLErrorDomain" && code == NS_URL_ERROR_CANCELLED)
            || (domain == "WebKitErrorDomain" && code == WEBKIT_ERROR_INTERRUPTED_BY_POLICY)
        {
            (state.callbacks.on_loading_change)(false);
            return;
        }

        let url = current_url_of(webview);
        let description = error.localizedDescription().to_string();
        emit_history(&state, webview);
        (state.callbacks.on_loading_change)(false);
        (state.callbacks.on_progress_change)(0.0);
        (state.callbacks.on_load_state)(WebViewLoadEvent::Failed {
            url,
            error: description,
        });
    }

    fn attach_download(&self, download: &AnyObject) {
        let Some(state) = self.live_state() else {
            return;
        };

        // SAFETY: retaining the live `WKDownload` and assigning `self` as its delegate.
        if let Some(retained) =
            unsafe { Retained::<AnyObject>::retain(download as *const AnyObject as *mut AnyObject) }
        {
            unsafe {
                let _: () = msg_send![&*retained, setDelegate: self];
            }
            state.active_downloads.borrow_mut().push(retained);
        }
    }

    fn release_download(&self, download: &AnyObject) {
        let Some(state) = self.ivars().state.borrow().upgrade() else {
            return;
        };

        let target_ptr = download as *const AnyObject;
        let mut list = state.active_downloads.borrow_mut();
        list.retain(|item| Retained::as_ptr(item) != target_ptr);
    }
}

fn current_url_of(webview: &AnyObject) -> String {
    // SAFETY: reading `[WKWebView URL]` on the main thread.
    let url: Option<Retained<NSURL>> = unsafe { msg_send![webview, URL] };
    url.and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn current_title_of(webview: &AnyObject) -> String {
    // SAFETY: reading `[WKWebView title]` on the main thread.
    let title: Option<Retained<NSString>> = unsafe { msg_send![webview, title] };
    title.map(|s| s.to_string()).unwrap_or_default()
}

fn emit_history(state: &MacOsState, webview: &AnyObject) {
    // SAFETY: reading `canGoBack` / `canGoForward` on live `WKWebView`.
    let (back, fwd): (Bool, Bool) = unsafe {
        (
            msg_send![webview, canGoBack],
            msg_send![webview, canGoForward],
        )
    };
    (state.callbacks.on_history_change)(back.as_bool(), fwd.as_bool());
}

pub(super) struct SchemeHandlerIvars {
    pub(super) handler: CustomProtocolHandler,
    pub(super) state: RefCell<Weak<MacOsState>>,
}

define_class!(
    /// Main-thread `WKURLSchemeHandler` bridging custom URI schemes to a Rust callback.
    // SAFETY: `NSObject` has no subclassing invariants; holds only a `Weak` to `MacOsState`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ElgWebViewSchemeHandler"]
    #[ivars = SchemeHandlerIvars]
    pub(super) struct ElgSchemeHandler;

    impl ElgSchemeHandler {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_task(&self, _webview: &AnyObject, task: &AnyObject) {
            if self
                .ivars()
                .state
                .borrow()
                .upgrade()
                .is_none_or(|state| state.destroyed.get())
            {
                return;
            }

            // SAFETY: reading `[WKURLSchemeTask request]` on the main thread.
            let request: Option<Retained<NSURLRequest>> = unsafe { msg_send![task, request] };
            let Some(request) = request else {
                return;
            };
            let Some(ns_url) = request.URL() else {
                return;
            };

            let url = ns_url
                .absoluteString()
                .map(|s| s.to_string())
                .unwrap_or_default();
            let method = request
                .HTTPMethod()
                .map(|m| m.to_string())
                .unwrap_or_else(|| "GET".to_owned());
            let mut req_headers = Vec::new();
            if let Some(fields) = request.allHTTPHeaderFields() {
                for key in fields.allKeys().iter() {
                    if let Some(value) = fields.objectForKey(&key) {
                        req_headers.push((key.to_string(), value.to_string()));
                    }
                }
            }
            let body = request.HTTPBody().map(|data| data.to_vec()).unwrap_or_default();

            let req = WebViewRequest {
                url,
                method,
                headers: req_headers,
                body,
            };
            let resp: WebViewResponse = (self.ivars().handler)(&req);

            // Re-check teardown in case the app handler destroyed the webview.
            if self
                .ivars()
                .state
                .borrow()
                .upgrade()
                .is_none_or(|state| state.destroyed.get())
            {
                return;
            }

            let headers: Retained<NSMutableDictionary<NSString, NSString>> =
                NSMutableDictionary::new();
            let set_header = |name: &NSString, value: &NSString| {
                let key_ref: &ProtocolObject<dyn NSCopying> = ProtocolObject::from_ref(name);
                // SAFETY: both key and value are valid `NSString` instances on the main thread.
                unsafe {
                    headers.setObject_forKey(value, key_ref);
                }
            };
            let content_type = sanitize_header_fragment(&resp.content_type);
            set_header(ns_string!("Content-Type"), &NSString::from_str(&content_type));
            set_header(
                ns_string!("Content-Length"),
                &NSString::from_str(&resp.body.len().to_string()),
            );
            for (k, v) in &resp.headers {
                let k = sanitize_header_fragment(k);
                let v = sanitize_header_fragment(v);
                if k.is_empty() || k.eq_ignore_ascii_case("content-length") {
                    continue;
                }
                if k.eq_ignore_ascii_case("content-type") {
                    set_header(ns_string!("Content-Type"), &NSString::from_str(&v));
                } else {
                    set_header(&NSString::from_str(&k), &NSString::from_str(&v));
                }
            }

            let http_response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                NSHTTPURLResponse::alloc(),
                &ns_url,
                resp.status as isize,
                Some(ns_string!("HTTP/1.1")),
                Some(&headers),
            );
            let Some(http_response) = http_response else {
                return;
            };
            let ns_data = NSData::with_bytes(&resp.body);

            // SAFETY: delivering response, body, and completion to live `WKURLSchemeTask`.
            unsafe {
                let _: () = msg_send![task, didReceiveResponse: &*http_response];
                let _: () = msg_send![task, didReceiveData: &*ns_data];
                let _: () = msg_send![task, didFinish];
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _webview: &AnyObject, _task: &AnyObject) {
            // Responses are delivered synchronously inside `startURLSchemeTask:`.
        }
    }

    unsafe impl NSObjectProtocol for ElgSchemeHandler {}
);

impl ElgSchemeHandler {
    pub(super) fn new(mtm: MainThreadMarker, handler: CustomProtocolHandler) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(SchemeHandlerIvars {
            handler,
            state: RefCell::new(Weak::new()),
        });
        // SAFETY: standard `NSObject` init with initialized ivars.
        unsafe { msg_send![super(this), init] }
    }
}
