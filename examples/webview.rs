//! Embedded WebView showcase: toolbar navigation, live URL bar, inline HTML, and JS <-> Rust IPC.
//!
//! Run on desktop with:
//! `cargo run -p eleganceui-examples --example webview --features webview`

use eleganceui::prelude::*;
use std::process::ExitCode;

const INITIAL_URL: &str = "https://eleganceui.github.io/elegance-docs/";

const INLINE_IPC_HTML: &str = r#"<!doctype html>
<html>
<head>
  <meta charset="utf-8" />
  <title>Elegance IPC Demo</title>
  <style>
    body {
      font-family: system-ui, -apple-system, sans-serif;
      margin: 32px;
      color: #1c1c1e;
      background: #f5f5f7;
    }
    .card {
      background: #ffffff;
      border-radius: 12px;
      padding: 24px;
      box-shadow: 0 2px 10px rgba(0, 0, 0, 0.06);
      max-width: 560px;
    }
    button {
      padding: 8px 14px;
      border-radius: 8px;
      border: 1px solid #d1d1d6;
      background: #007aff;
      color: #fff;
      font-size: 14px;
      cursor: pointer;
    }
    pre {
      background: #1c1c1e;
      color: #f5f5f7;
      padding: 12px;
      border-radius: 8px;
      overflow-x: auto;
    }
  </style>
</head>
<body>
  <div class="card">
    <h1>Elegance WebView IPC</h1>
    <p>Click the button below to post a message from JavaScript to Rust, or click "Ping JS" in the toolbar.</p>
    <button onclick="window.elegance.postMessage('Hello from JavaScript at ' + new Date().toLocaleTimeString())">
      Send JS -> Rust Message
    </button>
    <h3>Messages from Rust:</h3>
    <pre id="log">(waiting for Rust...)</pre>
  </div>
  <script>
    const log = document.getElementById('log');
    window.elegance.onMessage(function(payload) {
      log.textContent = payload + '\n' + log.textContent;
    });
  </script>
</body>
</html>"#;

#[component]
fn WebViewBrowser() -> impl IntoView {
    let address = State::new(String::from(INITIAL_URL));
    let last_message = State::new(String::from("No messages yet"));
    let web = WebViewHandle::new();

    elg! {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Button(Image("arrow-left"), move || web.go_back())
                    .disabled(move || !web.can_go_back().get())
                Button(Image("arrow-right"), move || web.go_forward())
                    .disabled(move || !web.can_go_forward().get())
                Button(Image("arrow-clockwise"), move || web.reload())

                TextField("URL", address)
                    .on_submit(move || web.load_url(address.get()))
                    .frame(max_width: .infinity)

                Button("IPC Demo", move || {
                    web.load_html(INLINE_IPC_HTML, None);
                })
                Button("Ping JS", move || {
                    web.post_message("Pong from Rust!");
                })
                Button("DevTools", move || {
                    web.open_devtools();
                })

                if web.is_loading().get() {
                    Progress(web.progress())
                        .style(CircularProgressStyle::new().size(16.0).line_width(2.0))
                }
            }
            .padding(8)

            Separator()

            WebView(INITIAL_URL)
                .controller(web)
                .profile(.ephemeral)
                .devtools(true)
                .on_navigate(|req| {
                    if req.url.starts_with("https://")
                        || req.url.starts_with("http://")
                        || req.url.starts_with("about:")
                        || req.url.starts_with("data:")
                    {
                        NavigationDecision::Allow
                    } else {
                        NavigationDecision::Cancel
                    }
                })
                .on_new_window(|_| NewWindowDecision::OpenInCurrent)
                .on_message(move |payload| {
                    last_message.set(payload.to_owned());
                })
                .frame(max_width: .infinity, max_height: .infinity)

            Separator()

            HStack(spacing: 12) {
                Text(move || {
                    let title = web.title().get();
                    if title.is_empty() {
                        web.url().get()
                    } else {
                        format!("{title} ({})", web.url().get())
                    }
                })
                .foreground_style(.secondary)
                .frame(max_width: .infinity, alignment: .leading)

                Text("IPC: {last_message}")
                    .foreground_style(.secondary)
            }
            .padding(8)
        }
    }
}

fn main() -> Result<ExitCode, Error> {
    App::new()
        .window(
            WindowDesc::new("Elegance WebView").size(1040, 720),
            WebViewBrowser,
        )
        .run()
}
