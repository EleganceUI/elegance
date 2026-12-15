//! What a page needs before anything runs: the clock, the place for log lines, and what a panic
//! says. A panic ends the program on the web, so it must be told where it can be read.

use elg_core::{LogLevel, set_clock_source, set_log_sink};
use wasm_bindgen::JsValue;

/// Sets up the page for the program, once: seconds are `performance.now()`, log lines go to the
/// console of the browser, and a panic is written there and in the page, in the element with the id
/// `mount`, and marks the page `data-elegance="failed"` (see [`mark_state`]). A second call does nothing.
pub fn init(mount: &str) {
    let first = set_clock_source(now);

    if !first {
        return;
    }

    set_log_sink(log);

    let mount = mount.to_owned();

    std::panic::set_hook(Box::new(move |info| {
        let message = format!("the program panicked: {info}");

        web_sys::console::error_1(&JsValue::from_str(&message));

        show_failure(&mount, &message);
    }));
}

/// Seconds on the clock of the page.
fn now() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now() / 1000.0)
}

fn log(level: LogLevel, message: &str) {
    // The message has its prefix already.
    let line = JsValue::from_str(message);

    match level {
        LogLevel::Error => web_sys::console::error_1(&line),
        LogLevel::Warning => web_sys::console::warn_1(&line),
        LogLevel::Info | LogLevel::Debug => web_sys::console::log_1(&line),
    }
}

/// Writes `message` into the page, where a person who has no console open can read it.
pub fn show_failure(mount: &str, message: &str) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };

    if let Some(root) = document.document_element() {
        let _ = root.set_attribute("data-elegance", "failed");
    }

    let Some(element) = document.get_element_by_id(mount) else {
        return;
    };

    if let Ok(text) = document.create_element("pre") {
        text.set_text_content(Some(message));

        let _ = text.set_attribute(
            "style",
            "position:absolute;inset:0;margin:0;padding:16px;overflow:auto;white-space:pre-wrap;\
             background:#300;color:#fdd;font:14px monospace;",
        );
        let _ = element.append_child(&text);
    }
}

/// Says in the page how the program is, as the attribute `data-elegance` of its root element: a
/// page that loads it, and a tool that drives the page, can wait for a word of it.
pub fn mark_state(state: &str) {
    if let Some(root) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
    {
        let _ = root.set_attribute("data-elegance", state);
    }
}
