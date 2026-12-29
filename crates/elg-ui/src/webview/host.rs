//! Environment key supplying the active window's [`WebViewBackend`].

use crate::environment::{EnvironmentKey, EnvironmentValues};
use elg_platform::webview::WebViewBackend;
use std::rc::Rc;

/// The webview backend for the current window, if embedded webviews are supported.
///
/// Desktop windows inject a native OS backend (WebView2 on Windows, WKWebView on macOS, etc.),
/// WebAssembly windows inject the DOM `<iframe>` backend, and headless `TestWindow` instances can
/// inject a `FakeWebView` backend.
pub struct WebViewHostKey;

impl EnvironmentKey for WebViewHostKey {
    type Value = Option<Rc<dyn WebViewBackend>>;

    const NAME: &'static str = "elg.webview_host";

    fn default_value(_: &EnvironmentValues) -> Option<Rc<dyn WebViewBackend>> {
        None
    }
}
