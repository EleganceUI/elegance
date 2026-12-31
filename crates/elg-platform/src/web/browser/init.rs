//! What a page needs before anything runs: the clock, the place for log lines, and what a panic
//! says. A panic ends the program on the web, so it must be told where it can be read.

use elg_core::{Date, LogLevel, set_clock_source, set_log_sink, set_today_source};
use wasm_bindgen::{JsCast, JsValue};

/// Sets up the page for the program, once: seconds are `performance.now()`, log lines go to the
/// console of the browser, and a panic is written there and in the page, in the element with the id
/// `mount`, and marks the page `data-elegance="failed"` (see [`mark_state`]). A second call does nothing.
pub fn init(mount: &str) {
    let first = set_clock_source(now);

    if !first {
        return;
    }

    set_today_source(today);
    set_log_sink(log);
    elg_core::profile::set_profiler(&ZoneTimes);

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

/// The day it is in the time zone of the browser.
fn today() -> Option<Date> {
    let now = js_sys::Date::new_0();

    Date::new(
        now.get_full_year() as i32,
        now.get_month() + 1,
        now.get_date(),
    )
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

    // What the graphics library asks for is the high-performance adapter; a browser may give one kind
    // and not the other, which says what to change.
    let plain = request_adapter(&gpu, None).await;
    let fast = request_adapter(&gpu, Some("high-performance")).await;

    match (plain, fast) {
        (Ok(Some(_)), Ok(None)) => {
            "the browser gives an adapter when asked for any, and none when asked for the \
             high-performance one that this page asks for"
                .into()
        }
        (Ok(Some(info)), Ok(Some(_))) => format!(
            "the browser gave an adapter when asked ({info}), but the graphics library did not \
             find it or could not use it"
        ),
        (Ok(None), _) => "the browser has WebGPU but gave no adapter: the graphics card or its \
                          driver is on its list of those it does not use, or hardware acceleration \
                          is off (in Chrome: Settings, System, \"Use graphics acceleration when \
                          available\"; chrome://gpu says what it found)"
            .into(),
        (Err(error), _) | (_, Err(error)) => {
            format!("the browser has WebGPU but refused to give an adapter: {error}")
        }
    }
}

/// Asks `gpu.requestAdapter()`, with the power preference if one is given: a word for the adapter
/// when it gave one (its vendor, architecture and whether it is the browser's fallback), None when it
/// gave none.
async fn request_adapter(gpu: &JsValue, power: Option<&str>) -> Result<Option<String>, String> {
    let request = js_sys::Reflect::get(gpu, &JsValue::from_str("requestAdapter"))
        .ok()
        .and_then(|function| function.dyn_into::<js_sys::Function>().ok())
        .ok_or("`requestAdapter` is missing")?;

    let options = js_sys::Object::new();

    if let Some(power) = power {
        let _ = js_sys::Reflect::set(
            &options,
            &JsValue::from_str("powerPreference"),
            &JsValue::from_str(power),
        );
    }

    let promise = request
        .call1(gpu, &options)
        .map_err(|error| format!("{error:?}"))?
        .dyn_into::<js_sys::Promise>()
        .map_err(|_| "`requestAdapter` gave no promise")?;

    let adapter = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|error| format!("{error:?}"))?;

    if adapter.is_null() || adapter.is_undefined() {
        return Ok(None);
    }

    Ok(Some(describe_adapter(&adapter)))
}

/// The vendor, architecture and kind of an adapter, as far as the browser says.
fn describe_adapter(adapter: &JsValue) -> String {
    let info = js_sys::Reflect::get(adapter, &JsValue::from_str("info")).unwrap_or(JsValue::NULL);
    let text = |name: &str| {
        js_sys::Reflect::get(&info, &JsValue::from_str(name))
            .ok()
            .and_then(|value| value.as_string())
            .filter(|value| !value.is_empty())
    };

    let fallback = js_sys::Reflect::get(&info, &JsValue::from_str("isFallbackAdapter"))
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false);

    let mut parts: Vec<String> = ["vendor", "architecture", "device", "description"]
        .iter()
        .filter_map(|name| text(name))
        .collect();

    if fallback {
        parts.push("a fallback (software) adapter".into());
    }

    if parts.is_empty() {
        "no details given".into()
    } else {
        parts.join(", ")
    }
}

/// Puts a mark of this name on the timeline of the page (`performance.mark`), which the tools of the
/// browser show and `performance.getEntriesByType("mark")` lists: when the program began, when the
/// graphics were ready, when the first turn was done.
pub fn mark(name: &str) {
    if let Some(performance) = web_sys::window().and_then(|window| window.performance()) {
        let _ = performance.mark(name);
    }
}

/// The value of `name` in the query string of the page (`?name=value`), if it has one. Nothing is
/// decoded: it is for words such as `full`.
pub fn query_param(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;

    search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_owned())
}

/// The id of the element that a page's app goes in unless it says another: the one with the id `app`,
/// which is made (filling the page, in its body) where the page has none.
pub fn default_mount() -> String {
    const ID: &str = "app";

    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return ID.to_owned();
    };

    if document.get_element_by_id(ID).is_none()
        && let Some(body) = document.body()
        && let Ok(element) = document.create_element("div")
    {
        element.set_id(ID);

        let _ = element.set_attribute("style", "position:fixed;inset:0;overscroll-behavior:none");
        let _ = body.append_child(&element);
    }

    ID.to_owned()
}

/// How many zones of work the page keeps the times of (the start of the program is what is looked at).
const ZONE_LIMIT: usize = 128;

/// Keeps the time of each zone of work (`elg_zone!`: layout, paint, pipelines, glyph fields, present) in
/// the array `window.elegance_zones` as `[name, start, end]` in milliseconds on the clock of the page,
/// for the first `ZONE_LIMIT` of them; a tool that drives the page reads it.
struct ZoneTimes;

thread_local! {
    /// The zones that are open: their names and when they began, none for one that is not kept.
    static OPEN: std::cell::RefCell<Vec<Option<(&'static str, f64)>>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static KEPT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now())
}

impl elg_core::profile::Profiler for ZoneTimes {
    fn zone_begin(&self, name: &'static str) {
        let keep = KEPT.get() < ZONE_LIMIT;

        OPEN.with(|open| {
            open.borrow_mut().push(keep.then(|| (name, now_ms())));
        });
    }

    fn zone_end(&self) {
        let Some(Some((name, start))) = OPEN.with(|open| open.borrow_mut().pop()) else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let key = JsValue::from_str("elegance_zones");
        let zones = match js_sys::Reflect::get(&window, &key) {
            Ok(existing) if existing.is_object() => existing.unchecked_into::<js_sys::Array>(),
            _ => {
                let made = js_sys::Array::new();

                let _ = js_sys::Reflect::set(&window, &key, &made);

                made
            }
        };
        let entry = js_sys::Array::of3(
            &JsValue::from_str(name),
            &JsValue::from_f64(start),
            &JsValue::from_f64(now_ms()),
        );

        zones.push(&entry);
        KEPT.set(KEPT.get() + 1);
    }

    fn plot(&self, _name: &'static str, _value: i64) {}

    fn frame_mark(&self) {}

    fn message(&self, _text: &str) {}
}
