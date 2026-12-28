//! Declarative embedded webview (`WebView`) and its reactive/imperative controller
//! (`WebViewHandle`).

mod handle;
mod host;
mod view;

pub use elg_platform::webview::{
    AutoplayPolicy, CookieSameSite, CookiesCallback, CustomProtocolHandler, DownloadDecision,
    DownloadRequest, EvalResultCallback, MAX_COOKIE_FIELD_BYTES, MAX_CUSTOM_HEADERS,
    MAX_CUSTOM_PROTOCOL_RESPONSE_BYTES, MAX_IPC_BYTES, MAX_PROFILE_NAME_BYTES, MAX_URL_BYTES,
    NavigationDecision, NavigationDecisionRequest, NewWindowDecision, NewWindowRequest,
    StorageEntriesCallback, StorageGetCallback, StorageKeysCallback, UnavailableWebViewBackend,
    WebStorageKind, WebViewBackend, WebViewBounds, WebViewCallbacks, WebViewConfig, WebViewCookie,
    WebViewDataKinds, WebViewError, WebViewId, WebViewInstance, WebViewLoadEvent, WebViewProfile,
    WebViewRequest, WebViewResponse, WebViewSource,
};
pub use handle::{WebStorageHandle, WebViewHandle};
pub use host::WebViewHostKey;
pub use view::{IntoWebViewSource, WebView};
