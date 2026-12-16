//! What a page needs before anything runs: the clock, the place for log lines, and what a panic
//! says. A panic ends the program on the web, so it must be told where it can be read.

use elg_core::{LogLevel, set_clock_source, set_log_sink};
use wasm_bindgen::{JsCast, JsValue};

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

/// Why a page has no WebGPU, in words for the person who sees the page: what the browser has
/// (`navigator.gpu`), whether the page is a secure context, and whether the browser gave an adapter
/// when asked. The graphics library only says that it found none; this says which of the causes it is.
pub async fn explain_missing_webgpu() -> String {
    let Some(window) = web_sys::window() else {
        return "there is no window of a page".into();
    };

    let address = window.location().href().unwrap_or_default();
    let secure = window.is_secure_context();
    let gpu = js_sys::Reflect::get(window.navigator().as_ref(), &JsValue::from_str("gpu"))
        .ok()
        .filter(|gpu| !gpu.is_undefined() && !gpu.is_null());

    let Some(gpu) = gpu else {
        return if secure {
            format!("this browser has no WebGPU (`navigator.gpu` is missing) at {address}")
        } else {
            format!(
                "WebGPU is only there for a secure page, and {address} is not one: open the page as \
                 http://localhost:PORT/ or over https"
            )
        };
    };

    match request_adapter(&gpu).await {
        Ok(true) => {
            "the browser gave an adapter when asked, but the graphics library did not find it"
                .into()
        }
        Ok(false) => "the browser has WebGPU but gave no adapter: the graphics card or its driver \
                      is on its list of those it does not use, or hardware acceleration is off \
                      (in Chrome: Settings, System, \"Use graphics acceleration when available\"; \
                      chrome://gpu says what it found)"
            .into(),
        Err(error) => format!("the browser has WebGPU but refused to give an adapter: {error}"),
    }
}

/// Asks `gpu.requestAdapter()`; true when it gave one.
async fn request_adapter(gpu: &JsValue) -> Result<bool, String> {
    let request = js_sys::Reflect::get(gpu, &JsValue::from_str("requestAdapter"))
        .ok()
        .and_then(|function| function.dyn_into::<js_sys::Function>().ok())
        .ok_or("`requestAdapter` is missing")?;

    let promise = request
        .call0(gpu)
        .map_err(|error| format!("{error:?}"))?
        .dyn_into::<js_sys::Promise>()
        .map_err(|_| "`requestAdapter` gave no promise")?;

    let adapter = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|error| format!("{error:?}"))?;

    Ok(!adapter.is_null() && !adapter.is_undefined())
}
