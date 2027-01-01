//! Real desktop WebView end-to-end smoke test (macOS `WKWebView` and Linux `WebKit2GTK 4.1`):
//! custom protocol, init scripts, bidirectional `window.elegance` IPC, `eval_js_result`,
//! native `HttpOnly` cookies, `localStorage`/`sessionStorage`, clipping bounds, and deterministic
//! teardown.

fn main() {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    smoke::main();

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    println!("webview_smoke: desktop WebKit smoke test skipped on this OS");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod smoke {
    use elg_geometry::Rect;
    use elg_platform::webview::{
        DownloadDecision, NavigationDecision, NewWindowDecision, WebStorageKind, WebViewBounds,
        WebViewCallbacks, WebViewConfig, WebViewCookie, WebViewError, WebViewLoadEvent,
        WebViewProfile, WebViewResponse, WebViewSource,
    };
    use elg_platform::windowing::WinitPlatform;
    use elg_platform::{Platform, WindowDesc};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    type AsyncSlot<T> = Rc<RefCell<Option<Result<T, WebViewError>>>>;

    const PAGE_HTML: &str = r#"<!doctype html>
<html>
<head>
  <meta charset="utf-8" />
  <title>Elegance WebView Test</title>
</head>
<body>
  <h1 id="heading">Hello WebView</h1>
  <script>
    window.elegance.onMessage(function(payload) {
      window.elegance.postMessage('echo:' + payload);
    });
    window.elegance.postMessage('ready:' + window.__INIT_VALUE);
  </script>
</body>
</html>"#;

    pub fn main() {
        if !elg_platform::system_has_display() {
            println!("webview_smoke: no display, skipping");
            return;
        }

        if let Err(message) = run() {
            eprintln!("webview_smoke: {message}");
            std::process::exit(1);
        }

        println!("webview_smoke: ok");
    }

    fn pump_until(
        platform: &mut WinitPlatform,
        timeout: Duration,
        mut done: impl FnMut() -> bool,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let _ = platform.wait_event(Some(Duration::from_millis(10)));
            while platform.poll_event().is_some() {}
            if done() {
                return true;
            }
        }
        done()
    }

    fn run() -> Result<(), String> {
        let mut platform = WinitPlatform::new().map_err(|e| e.to_string())?;
        let window = platform
            .create_window(&WindowDesc {
                title: "WebView Smoke".to_owned(),
                size: (640.0, 480.0),
                ..WindowDesc::default()
            })
            .map_err(|e| e.to_string())?;

        let backend = platform
            .webview_backend(window)
            .ok_or("expected desktop WebViewBackend")?;

        let protocol_hits = Rc::new(Cell::new(0_usize));
        let titles = Rc::new(RefCell::new(Vec::<String>::new()));
        let messages = Rc::new(RefCell::new(Vec::<String>::new()));
        let load_events = Rc::new(RefCell::new(Vec::<WebViewLoadEvent>::new()));
        let navigated_urls = Rc::new(RefCell::new(Vec::<String>::new()));

        let protocol_hits_cb = protocol_hits.clone();
        let config = WebViewConfig {
            initial_source: WebViewSource::Url("app://local/index.html".to_owned()),
            profile: WebViewProfile::Ephemeral,
            devtools: false,
            init_scripts: vec!["window.__INIT_VALUE = 42;".to_owned()],
            custom_protocols: vec![(
                "app".to_owned(),
                Rc::new(move |req| {
                    protocol_hits_cb.set(protocol_hits_cb.get() + 1);
                    if req.url == "app://local/index.html" {
                        WebViewResponse::html(PAGE_HTML).header("X-Elegance-Test", "ok")
                    } else {
                        WebViewResponse::not_found()
                    }
                }),
            )],
            ..WebViewConfig::default()
        };

        let titles_cb = titles.clone();
        let messages_cb = messages.clone();
        let load_events_cb = load_events.clone();
        let navigated_cb = navigated_urls.clone();
        let callbacks = WebViewCallbacks {
            on_url_change: Rc::new(|_| {}),
            on_title_change: Rc::new(move |title| titles_cb.borrow_mut().push(title)),
            on_loading_change: Rc::new(|_| {}),
            on_progress_change: Rc::new(|_| {}),
            on_history_change: Rc::new(|_, _| {}),
            on_load_state: Rc::new(move |ev| load_events_cb.borrow_mut().push(ev)),
            on_navigate: Rc::new(move |req| {
                navigated_cb.borrow_mut().push(req.url.clone());
                if req.url.starts_with("blocked://") {
                    NavigationDecision::Cancel
                } else {
                    NavigationDecision::Allow
                }
            }),
            on_new_window: Rc::new(|_| NewWindowDecision::Cancel),
            on_message: Rc::new(move |payload| messages_cb.borrow_mut().push(payload.to_owned())),
            on_download: Rc::new(|_| DownloadDecision::Cancel),
            on_focus_change: Rc::new(|_| {}),
            on_escape_key: Rc::new(|| {}),
        };

        let webview = match backend.create(config, callbacks) {
            Ok(wv) => wv,
            #[cfg(target_os = "linux")]
            Err(WebViewError::Unavailable(msg)) => {
                println!("webview_smoke: skipped on Linux ({msg})");
                return Ok(());
            }
            Err(e) => return Err(format!("create failed: {e}")),
        };

        // Exercise bounds, clipping, transparency, and zoom.
        webview.set_bounds(WebViewBounds {
            drawn_frame: Rect::new(0.0, 0.0, 640.0, 480.0),
            visible_rect: Rect::new(0.0, 20.0, 640.0, 440.0),
            visible: true,
            scale: 2.0,
        });
        webview.set_transparent(true);
        webview.set_transparent(false);
        webview.set_zoom(1.25);
        webview.set_zoom(1.0);

        // Pre-seed an HttpOnly cookie before the deferred initial load starts.
        let seeded_cookie = WebViewCookie::new("elg_sid", "secret_token", "example.com")
            .path("/app")
            .http_only(true)
            .secure(true);
        webview.set_cookie(&seeded_cookie);

        // Wait for custom protocol load + finish + initial JS -> Rust IPC message.
        let loaded = pump_until(&mut platform, Duration::from_secs(10), || {
            let finished = load_events
                .borrow()
                .iter()
                .any(|e| matches!(e, WebViewLoadEvent::Finished { .. }));
            let got_ready = messages.borrow().iter().any(|m| m == "ready:42");
            finished && got_ready
        });
        if !loaded {
            return Err(format!(
                "timed out waiting for initial load/IPC; protocol_hits={}, events={:?}, messages={:?}",
                protocol_hits.get(),
                *load_events.borrow(),
                *messages.borrow()
            ));
        }

        if protocol_hits.get() == 0 {
            return Err("custom protocol handler was never invoked".to_owned());
        }
        if !titles.borrow().iter().any(|t| t == "Elegance WebView Test") {
            return Err(format!(
                "expected title not observed: {:?}",
                *titles.borrow()
            ));
        }

        // Test Rust -> JS -> Rust round-trip IPC.
        webview.post_message("ping-from-rust");
        let echoed = pump_until(&mut platform, Duration::from_secs(5), || {
            messages.borrow().iter().any(|m| m == "echo:ping-from-rust")
        });
        if !echoed {
            return Err(format!(
                "Rust -> JS -> Rust IPC echo missing; messages={:?}",
                *messages.borrow()
            ));
        }

        // Test eval_js_result across primitives, undefined, and thrown errors.
        let eval_checks: &[(&str, Result<&str, bool>)] = &[
            ("window.__INIT_VALUE", Ok("42")),
            ("true", Ok("true")),
            ("'hello'", Ok("\"hello\"")),
            ("null", Ok("null")),
            ("undefined", Ok("null")),
            ("throw new Error('boom')", Err(true)),
        ];
        for &(script, expected) in eval_checks {
            let slot: AsyncSlot<String> = Rc::new(RefCell::new(None));
            let slot_cb = slot.clone();
            webview.eval_js_result(
                script,
                Box::new(move |res| {
                    *slot_cb.borrow_mut() = Some(res);
                }),
            );
            let done = pump_until(&mut platform, Duration::from_secs(5), || {
                slot.borrow().is_some()
            });
            if !done {
                return Err(format!("eval_js_result timed out for `{script}`"));
            }
            let got = slot.borrow_mut().take().unwrap();
            match (expected, got) {
                (Ok(want), Ok(actual)) if actual == want => {}
                (Err(true), Err(WebViewError::ScriptFailed(_))) => {}
                (want, actual) => {
                    return Err(format!(
                        "eval_js_result mismatch for `{script}`: want={want:?}, got={actual:?}"
                    ));
                }
            }
        }

        // Test HttpOnly cookie retrieval (filtered and unfiltered) + deletion.
        let cookies_slot: AsyncSlot<Vec<WebViewCookie>> = Rc::new(RefCell::new(None));
        let cookies_cb = cookies_slot.clone();
        webview.get_cookies(
            Some("https://example.com/app/dashboard"),
            Box::new(move |res| {
                *cookies_cb.borrow_mut() = Some(res);
            }),
        );
        if !pump_until(&mut platform, Duration::from_secs(5), || {
            cookies_slot.borrow().is_some()
        }) {
            return Err("get_cookies timed out".to_owned());
        }
        let cookies = cookies_slot
            .borrow_mut()
            .take()
            .unwrap()
            .map_err(|e| format!("get_cookies error: {e}"))?;
        let found = cookies
            .iter()
            .find(|c| c.name == "elg_sid")
            .ok_or_else(|| format!("seeded HttpOnly cookie missing: {cookies:?}"))?;
        if found.value != "secret_token" || !found.http_only || !found.secure {
            return Err(format!("unexpected cookie fields: {found:?}"));
        }

        webview.delete_cookie("elg_sid", "example.com", "/app");
        let deleted_deadline = Instant::now() + Duration::from_secs(5);
        let mut deleted = false;
        while Instant::now() < deleted_deadline {
            let check: Rc<RefCell<Option<Vec<WebViewCookie>>>> = Rc::new(RefCell::new(None));
            let check_cb = check.clone();
            webview.get_cookies(
                None,
                Box::new(move |res| {
                    if let Ok(list) = res {
                        *check_cb.borrow_mut() = Some(list);
                    }
                }),
            );
            if pump_until(&mut platform, Duration::from_millis(200), || {
                check.borrow().is_some()
            }) && check
                .borrow()
                .as_ref()
                .is_some_and(|list| list.iter().all(|c| c.name != "elg_sid"))
            {
                deleted = true;
                break;
            }
        }
        if !deleted {
            return Err("delete_cookie did not remove elg_sid".to_owned());
        }

        // Test localStorage / sessionStorage via load_html with an https base URL.
        webview.load_html(
            "<!doctype html><html><head><title>Storage Page</title></head><body>ok</body></html>",
            Some("https://example.com/"),
        );
        let storage_page_loaded = pump_until(&mut platform, Duration::from_secs(5), || {
            titles.borrow().iter().any(|t| t == "Storage Page")
        });
        if !storage_page_loaded {
            return Err("timed out loading storage test HTML page".to_owned());
        }

        webview.storage_set(WebStorageKind::Session, "theme", "dark");
        let got_storage: AsyncSlot<Option<String>> = Rc::new(RefCell::new(None));
        let got_storage_cb = got_storage.clone();
        webview.storage_get(
            WebStorageKind::Session,
            "theme",
            Box::new(move |res| {
                *got_storage_cb.borrow_mut() = Some(res);
            }),
        );
        if !pump_until(&mut platform, Duration::from_secs(5), || {
            got_storage.borrow().is_some()
        }) {
            return Err("storage_get timed out".to_owned());
        }
        let val = got_storage
            .borrow_mut()
            .take()
            .unwrap()
            .map_err(|e| format!("storage_get error: {e}"))?;
        if val.as_deref() != Some("dark") {
            return Err(format!("expected sessionStorage theme=dark, got {val:?}"));
        }

        // Verify hiding bounds and deterministic teardown do not panic.
        webview.set_bounds(WebViewBounds {
            drawn_frame: Rect::new(0.0, 0.0, 640.0, 480.0),
            visible_rect: Rect::default(),
            visible: false,
            scale: 2.0,
        });
        webview.destroy();
        let _ = platform.wait_event(Some(Duration::from_millis(20)));
        while platform.poll_event().is_some() {}

        Ok(())
    }
}
