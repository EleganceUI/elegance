//! Headless integration tests for `WebView`, `WebViewHandle`, `elg!` DSL, dot shorthands,
//! drawn-frame/scroll-clip synchronization, modal occlusion, focus bridging, and teardown.

use eleganceui::prelude::*;
use eleganceui::test::{
    FakeDesktop, FakeHistoryAction, FakeWebViewHost, TestWindow, TestWindowOptions,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

type AsyncSlot<T> = Rc<RefCell<Option<Result<T, WebViewError>>>>;

#[test]
fn declarative_webview_in_elg_tracks_reactive_url_and_controller_commands() {
    let url = State::new(String::from("https://eleganceui.github.io/elegance-docs/"));
    let web = WebViewHandle::new();
    let messages: Rc<RefCell<Vec<String>>> = Rc::default();
    let titles: Rc<RefCell<Vec<String>>> = Rc::default();
    let load_events: Rc<RefCell<Vec<WebViewLoadEvent>>> = Rc::default();

    let msgs_cb = messages.clone();
    let titles_cb = titles.clone();
    let loads_cb = load_events.clone();

    let view = elg! {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Button("Back", move || web.go_back())
                    .disabled(move || !web.can_go_back().get())
                Button("Forward", move || web.go_forward())
                    .disabled(move || !web.can_go_forward().get())
                Button("Reload", move || web.reload())

                if web.is_loading().get() {
                    Text("Loading...")
                }
            }
            .frame(height: 40)

            WebView(url)
                .controller(web)
                .profile(.ephemeral)
                .autoplay(.allow_muted)
                .user_agent("EleganceTest/1.0")
                .devtools(true)
                .context_menu(false)
                .init_script("window.__boot = true;")
                .custom_protocol("app", |req| {
                    WebViewResponse::html(format!("<h1>{}</h1>", req.url))
                })
                .on_navigate(|req| {
                    if req.url.starts_with("https://") {
                        NavigationDecision::Allow
                    } else if req.url.starts_with("http://external") {
                        NavigationDecision::OpenExternal
                    } else {
                        NavigationDecision::Cancel
                    }
                })
                .on_new_window(|req| {
                    if req.url.contains("same") {
                        NewWindowDecision::OpenInCurrent
                    } else {
                        NewWindowDecision::Cancel
                    }
                })
                .on_message(move |payload| {
                    msgs_cb.borrow_mut().push(payload.to_owned());
                })
                .on_title_change(move |title| {
                    titles_cb.borrow_mut().push(title.to_owned());
                })
                .on_load_state(move |event| {
                    loads_cb.borrow_mut().push(event.clone());
                })
                .on_download(|req| {
                    if req.suggested_filename.ends_with(".pdf") {
                        DownloadDecision::Allow(PathBuf::from("/tmp/doc.pdf"))
                    } else {
                        DownloadDecision::Cancel
                    }
                })
                .frame(max_width: .infinity, max_height: .infinity)
        }
    };

    let desktop = FakeDesktop::new();
    let mut window = TestWindow::with_options(
        view,
        TestWindowOptions::new()
            .size(800.0, 600.0)
            .scale(2.0)
            .desktop(desktop.clone()),
    );

    let fake = window.webview().expect("webview mounted");
    assert!(web.is_attached());
    assert_eq!(fake.profile(), &WebViewProfile::Ephemeral);
    assert_eq!(fake.autoplay(), AutoplayPolicy::AllowMuted);
    assert_eq!(fake.user_agent(), Some("EleganceTest/1.0"));
    assert!(fake.devtools_enabled());
    assert!(!fake.context_menu_enabled());
    assert_eq!(fake.init_scripts(), &["window.__boot = true;".to_owned()]);
    assert_eq!(fake.custom_protocol_schemes(), vec!["app".to_owned()]);
    assert_eq!(
        fake.last_url().as_deref(),
        Some("https://eleganceui.github.io/elegance-docs/")
    );

    // Bounds were synchronized from drawn_frame after paint.
    let bounds = fake.bounds().expect("bounds synced");
    assert!(bounds.visible);
    assert_eq!(bounds.scale, 2.0);
    assert_eq!(bounds.drawn_frame.width, 800.0);
    assert_eq!(bounds.drawn_frame.height, 560.0);
    assert_eq!(bounds.drawn_frame.y, 40.0);

    // Updating the reactive State<String> navigates in place without remounting.
    url.set(String::from(
        "https://eleganceui.github.io/elegance-docs/guide",
    ));
    window.step();
    assert_eq!(window.webview_host().all().len(), 1);
    assert_eq!(
        fake.last_url().as_deref(),
        Some("https://eleganceui.github.io/elegance-docs/guide")
    );

    // Simulate backend lifecycle, history, title, and IPC messages.
    fake.simulate_load_event(WebViewLoadEvent::Started {
        url: "https://eleganceui.github.io/elegance-docs/guide".into(),
    });
    window.step();
    assert!(web.is_loading().get());
    assert!(window.text_labels().iter().any(|t| t == "Loading..."));

    fake.simulate_title("Elegance Guide");
    fake.simulate_history(true, false);
    fake.simulate_load_event(WebViewLoadEvent::Finished {
        url: "https://eleganceui.github.io/elegance-docs/guide".into(),
    });
    window.step();

    assert!(!web.is_loading().get());
    assert_eq!(web.progress().get(), 1.0);
    assert_eq!(web.title().get(), "Elegance Guide");
    assert!(web.can_go_back().get());
    assert!(!web.can_go_forward().get());
    assert_eq!(titles.borrow().as_slice(), &["Elegance Guide"]);
    assert_eq!(load_events.borrow().len(), 2);

    // Navigation policy + OpenExternal delegation.
    assert_eq!(
        fake.simulate_navigate("https://rust-lang.org", true, true),
        NavigationDecision::Allow
    );
    assert_eq!(
        fake.simulate_navigate("javascript:alert(1)", true, true),
        NavigationDecision::Cancel
    );
    assert_eq!(
        fake.simulate_navigate("http://external.example/auth", true, true),
        NavigationDecision::OpenExternal
    );
    assert_eq!(
        desktop.opened_urls(),
        vec!["http://external.example/auth".to_owned()]
    );

    // New window + download + custom protocol callbacks.
    assert_eq!(
        fake.simulate_new_window("https://example.com/same", true),
        NewWindowDecision::OpenInCurrent
    );
    assert_eq!(
        fake.simulate_new_window("https://popup.bad/", false),
        NewWindowDecision::Cancel
    );
    assert_eq!(
        fake.simulate_download(DownloadRequest {
            url: "https://example.com/manual.pdf".into(),
            suggested_filename: "manual.pdf".into(),
            mime_type: Some("application/pdf".into()),
            total_bytes: Some(1024),
        }),
        DownloadDecision::Allow(PathBuf::from("/tmp/doc.pdf"))
    );
    let proto_resp = fake
        .simulate_custom_protocol(
            "app",
            WebViewRequest {
                url: "app://local/hello".into(),
                method: "GET".into(),
                headers: Vec::new(),
                body: Vec::new(),
            },
        )
        .expect("app protocol registered");
    assert_eq!(proto_resp.status, 200);
    assert_eq!(
        String::from_utf8(proto_resp.body).unwrap(),
        "<h1>app://local/hello</h1>"
    );

    // Bidirectional messaging and eval_js_result.
    fake.simulate_message("{\"kind\":\"ready\"}");
    assert_eq!(messages.borrow().as_slice(), &["{\"kind\":\"ready\"}"]);

    web.post_message("{\"ack\":true}");
    assert_eq!(fake.posted_messages(), vec!["{\"ack\":true}".to_owned()]);

    fake.set_eval_handler(|script| Ok(format!("\"{script}\"")));
    let eval_out: Rc<RefCell<Option<Result<String, WebViewError>>>> = Rc::default();
    let eval_capture = eval_out.clone();
    web.eval_js_result("1 + 1", move |res| {
        *eval_capture.borrow_mut() = Some(res);
    });
    assert_eq!(
        eval_out.borrow().as_ref(),
        Some(&Ok("\"1 + 1\"".to_owned()))
    );

    // Imperative history, zoom, devtools, and clear_data commands.
    web.go_back();
    web.go_forward();
    web.reload();
    web.stop();
    assert_eq!(
        fake.history_actions(),
        vec![
            FakeHistoryAction::GoBack,
            FakeHistoryAction::GoForward,
            FakeHistoryAction::Reload,
            FakeHistoryAction::Stop,
        ]
    );

    web.set_zoom(1.5);
    assert_eq!(fake.zoom(), 1.5);
    web.set_zoom(f64::NAN);
    assert_eq!(fake.zoom(), 1.0);

    web.open_devtools();
    assert_eq!(fake.devtools_opened_count(), 1);

    web.clear_data(WebViewDataKinds::COOKIES | WebViewDataKinds::CACHE);
    assert_eq!(
        fake.cleared_data(),
        vec![WebViewDataKinds::COOKIES | WebViewDataKinds::CACHE]
    );
}

#[test]
fn devtools_blocked_by_default_and_unmount_destroys_deterministically() {
    let show = State::new(true);
    let web = WebViewHandle::new();

    let view = elg! {
        if show.get() {
            { WebView::html("<h1>Inline</h1>").controller(web) }
                .frame(width: 400, height: 300)
        }
    };

    let mut window = TestWindow::sized(view, 500.0, 400.0);
    let fake = window.webview().expect("webview mounted");
    assert!(!fake.devtools_enabled());
    assert_eq!(fake.last_html(), Some(("<h1>Inline</h1>".to_owned(), None)));

    // DevTools defaults to disabled: open_devtools is a no-op.
    web.open_devtools();
    assert_eq!(fake.devtools_opened_count(), 0);

    // Unmounting destroys the native webview and detaches the controller.
    show.set(false);
    window.step();

    assert!(fake.is_destroyed());
    assert!(!web.is_attached());

    let detached_result: Rc<RefCell<Option<Result<String, WebViewError>>>> = Rc::default();
    let capture = detached_result.clone();
    web.eval_js_result("document.title", move |res| {
        *capture.borrow_mut() = Some(res);
    });
    assert_eq!(
        detached_result.borrow().as_ref(),
        Some(&Err(WebViewError::Detached))
    );
}

#[test]
fn modal_sheet_hides_underlying_webview_and_restores_visibility_on_dismiss() {
    let sheet_open = State::new(false);

    let view = elg! {
        WebView()
            .frame(max_width: .infinity, max_height: .infinity)
            .sheet(sheet_open, || elg! {
                Text("Modal Sheet").padding(24)
            })
    };

    let mut window = TestWindow::sized(view, 600.0, 400.0);
    let fake = window.webview().expect("webview mounted");

    assert!(fake.bounds().expect("bounds").visible);

    sheet_open.set(true);
    window.step();
    assert!(
        !fake.bounds().expect("bounds").visible,
        "webview behind an open modal sheet must be hidden"
    );

    sheet_open.set(false);
    window.step();
    assert!(
        fake.bounds().expect("bounds").visible,
        "webview visibility must be restored after modal sheet closes"
    );
}

#[test]
fn focus_inside_native_webview_clears_text_field_focus() {
    let text = State::new(String::from("hello"));
    let view = elg! {
        VStack(spacing: 8) {
            TextField("Input", text)
            WebView().frame(width: 300, height: 200)
        }
    };

    let mut window = TestWindow::sized(view, 400.0, 300.0);
    let fake = window.webview().expect("webview mounted");

    // Tab into the TextField first.
    window.press_key(Key::Tab);
    window.step();
    let field_id = window.focus().focused().expect("TextField focused");
    assert!(window.focus().accepts_text_input());

    // Simulate user clicking inside the native webview.
    fake.simulate_focus(true);
    window.step();
    assert_ne!(window.focus().focused(), Some(field_id));
    assert!(!window.focus().accepts_text_input());
    assert!(fake.is_focused());
}

#[test]
fn unavailable_backend_reports_error_without_panicking() {
    let web = WebViewHandle::new();
    let host = Rc::new(FakeWebViewHost::new());
    host.fail_next_with(Some(WebViewError::Unavailable(
        "WebView2 Runtime not installed".to_owned(),
    )));

    let view = elg! {
        WebView("https://example.com").controller(web)
    };

    let _window = TestWindow::with_options(view, TestWindowOptions::new().webview_host(host));
    assert!(!web.is_attached());
    assert_eq!(
        web.last_error().get(),
        Some(WebViewError::Unavailable(
            "WebView2 Runtime not installed".to_owned()
        ))
    );
}

#[test]
fn scroll_view_clips_webview_visible_rect_and_hides_when_scrolled_out_of_sight() {
    let view = elg! {
        ScrollView {
            VStack(spacing: 0) {
                Rectangle().frame(width: 300, height: 50)
                WebView().frame(width: 300, height: 200)
                Rectangle().frame(width: 300, height: 600)
            }
        }
        .frame(width: 300, height: 200)
    };

    let mut window = TestWindow::sized(view, 300.0, 200.0);
    let fake = window.webview().expect("webview mounted");

    // Initially, webview occupies y = 50..250 inside a 0..200 viewport -> clipped to 50..200.
    let initial = fake.bounds().expect("initial bounds");
    assert!(initial.visible);
    assert_eq!(initial.drawn_frame.y, 50.0);
    assert_eq!(initial.drawn_frame.height, 200.0);
    assert_eq!(initial.visible_rect.y, 50.0);
    assert_eq!(initial.visible_rect.height, 150.0);

    // Scroll far past the webview so it is completely off-screen above the viewport.
    window.scroll(150.0, 100.0, 0.0, 400.0);
    window.step();

    let scrolled = fake.bounds().expect("scrolled bounds");
    assert!(
        !scrolled.visible,
        "webview scrolled completely out of sight must be hidden"
    );
    assert!(scrolled.visible_rect.is_empty());
}

#[test]
fn invalid_named_profile_and_oversized_ipc_payload_fail_without_panicking() {
    let web = WebViewHandle::new();
    let view = elg! {
        WebView("https://example.com")
            .controller(web)
            .profile(WebViewProfile::named("../escape"))
    };

    let _window = TestWindow::new(view);
    assert!(!web.is_attached());
    assert!(matches!(
        web.last_error().get(),
        Some(WebViewError::InvalidProfile(_))
    ));

    // Also verify oversized post_message fails cleanly without reaching backend.
    let web2 = WebViewHandle::new();
    let window2 = TestWindow::new(
        WebView::html_with_base("<p>ok</p>", "https://app.local/")
            .controller(web2)
            .profile(WebViewProfile::named("workspace-1")),
    );
    let fake = window2.webview().expect("mounted");
    assert_eq!(
        fake.profile(),
        &WebViewProfile::Named("workspace-1".to_owned())
    );
    assert_eq!(
        fake.last_html(),
        Some((
            "<p>ok</p>".to_owned(),
            Some("https://app.local/".to_owned())
        ))
    );

    web2.post_message("a".repeat(MAX_IPC_BYTES + 1));
    assert!(fake.posted_messages().is_empty());
    assert!(matches!(
        web2.last_error().get(),
        Some(WebViewError::PayloadTooLarge { .. })
    ));
}

#[test]
fn cookies_and_custom_headers_work_including_pre_mount_seeding_and_validation() {
    let web = WebViewHandle::new();

    // Pre-mount cookie seeding flushes automatically when the WebView attaches.
    web.set_cookie(
        WebViewCookie::new("session", "secret-token", ".example.com")
            .path("/")
            .expires(1_900_000_000)
            .http_only(true)
            .secure(true)
            .same_site(CookieSameSite::Strict),
    );

    let window = TestWindow::new(elg! {
        WebView("https://app.example.com/dashboard").controller(web)
    });
    let fake = window.webview().expect("mounted");

    assert_eq!(fake.cookies_snapshot().len(), 1);
    assert_eq!(fake.cookies_snapshot()[0].name, "session");
    assert!(fake.cookies_snapshot()[0].http_only);
    assert!(fake.cookies_snapshot()[0].secure);
    assert_eq!(fake.cookies_snapshot()[0].same_site, CookieSameSite::Strict);

    // Add a second cookie on another domain and query filtered by URL.
    web.set_cookie(WebViewCookie::new("prefs", "compact", "other.test").path("/"));

    let matched: AsyncSlot<Vec<WebViewCookie>> = Rc::default();
    let cap = matched.clone();
    web.cookies(Some("https://app.example.com/dashboard"), move |res| {
        *cap.borrow_mut() = Some(res);
    });
    let list = matched.borrow().clone().unwrap().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "session");

    // Secure cookie must not match plain http:// URL.
    let http_matched: AsyncSlot<Vec<WebViewCookie>> = Rc::default();
    let cap2 = http_matched.clone();
    web.cookies(Some("http://app.example.com/dashboard"), move |res| {
        *cap2.borrow_mut() = Some(res);
    });
    assert!(http_matched.borrow().clone().unwrap().unwrap().is_empty());

    // Delete single cookie, then clear remaining.
    web.delete_cookie("session", ".example.com", "/");
    assert_eq!(fake.cookies_snapshot().len(), 1);
    assert_eq!(fake.cookies_snapshot()[0].name, "prefs");

    web.clear_cookies();
    assert!(fake.cookies_snapshot().is_empty());

    // Invalid cookie is rejected cleanly without panicking.
    web.set_cookie(WebViewCookie::new("bad;name", "v", "example.com"));
    assert!(matches!(
        web.last_error().get(),
        Some(WebViewError::InvalidCookie(_))
    ));
    assert!(fake.cookies_snapshot().is_empty());

    // load_url_with_headers validates headers and forwards valid ones.
    web.load_url_with_headers(
        "https://api.example.com/me",
        [("Authorization", "Bearer abc"), ("X-Client", "Elegance")],
    );
    assert_eq!(
        fake.loaded_urls_with_headers(),
        vec![(
            "https://api.example.com/me".to_owned(),
            vec![
                ("Authorization".to_owned(), "Bearer abc".to_owned()),
                ("X-Client".to_owned(), "Elegance".to_owned()),
            ],
        )]
    );

    // Header injection attempt is rejected.
    web.load_url_with_headers(
        "https://api.example.com/me",
        [("X-Bad", "ok\r\nInjected: yes")],
    );
    assert!(matches!(
        web.last_error().get(),
        Some(WebViewError::InvalidHeader(_))
    ));
    assert_eq!(fake.loaded_urls_with_headers().len(), 1);
}

#[test]
fn local_and_session_storage_crud_and_isolation_work() {
    let web = WebViewHandle::new();
    let window = TestWindow::new(elg! {
        WebView().controller(web)
    });
    let fake = window.webview().expect("mounted");

    let local = web.local_storage();
    let session = web.session_storage();
    assert_eq!(local.kind(), WebStorageKind::Local);
    assert_eq!(session.kind(), WebStorageKind::Session);

    local.set("theme", "dark");
    local.set("lang", "en");
    session.set("draft", "hello \"world\"");

    let got_theme: AsyncSlot<Option<String>> = Rc::default();
    let cap = got_theme.clone();
    local.get("theme", move |res| {
        *cap.borrow_mut() = Some(res);
    });
    assert_eq!(
        got_theme.borrow().clone(),
        Some(Ok(Some("dark".to_owned())))
    );

    // Session storage is isolated from local storage.
    let got_draft_in_local: AsyncSlot<Option<String>> = Rc::default();
    let cap2 = got_draft_in_local.clone();
    local.get("draft", move |res| {
        *cap2.borrow_mut() = Some(res);
    });
    assert_eq!(got_draft_in_local.borrow().clone(), Some(Ok(None)));

    let keys_out: AsyncSlot<Vec<String>> = Rc::default();
    let cap3 = keys_out.clone();
    local.keys(move |res| {
        *cap3.borrow_mut() = Some(res);
    });
    assert_eq!(
        keys_out.borrow().clone(),
        Some(Ok(vec!["lang".to_owned(), "theme".to_owned()]))
    );

    let entries_out: AsyncSlot<Vec<(String, String)>> = Rc::default();
    let cap4 = entries_out.clone();
    session.entries(move |res| {
        *cap4.borrow_mut() = Some(res);
    });
    assert_eq!(
        entries_out.borrow().clone(),
        Some(Ok(vec![("draft".to_owned(), "hello \"world\"".to_owned())]))
    );

    local.remove("lang");
    assert_eq!(fake.local_storage_snapshot().len(), 1);

    local.clear();
    assert!(fake.local_storage_snapshot().is_empty());
    assert_eq!(fake.session_storage_snapshot().len(), 1);

    // clear_data(STORAGE) wipes both local and session storage.
    web.clear_data(WebViewDataKinds::STORAGE);
    assert!(fake.session_storage_snapshot().is_empty());
}
