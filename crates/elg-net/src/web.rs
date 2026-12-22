//! A request on the web is the `fetch` of the browser, run by the one thread of the page as a task
//! that waits for the browser without stopping it.

use super::{CANCELLED, FetchOptions, Response, STARTED, WAITING};
use elg_core::Error;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static ABORTS: RefCell<HashMap<u64, web_sys::AbortController>> = RefCell::new(HashMap::new());
}

pub(super) fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn cancel(id: u64) {
    let abort = ABORTS.with(|aborts| aborts.borrow_mut().remove(&id));
    if let Some(abort) = abort {
        abort.abort();
    }
}

/// Starts the request and calls `done` with what came, on the thread of the page, unless the task
/// was cancelled before it ended.
pub(super) fn start(
    id: u64,
    url: &str,
    options: FetchOptions,
    state: Arc<AtomicU8>,
    done: impl FnOnce(Result<Response, Error>) + Send + 'static,
) {
    let url = url.to_owned();

    wasm_bindgen_futures::spawn_local(async move {
        if state.load(Ordering::Acquire) == CANCELLED {
            return;
        }

        let result = get(id, &url, &options, &state).await;
        ABORTS.with(|aborts| {
            aborts.borrow_mut().remove(&id);
        });

        // Cancelled while it went on: nothing is told.
        if state
            .compare_exchange(WAITING, STARTED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            done(result);
        }
    });
}

/// The file that the page fetched before the program started, once: the page keeps what it fetched at
/// once in `elegance_early`, by the address it asked for, and the program takes it from there.
pub(super) fn take_early(url: &str) -> Option<Vec<u8>> {
    let early =
        js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("elegance_early")).ok()?;

    if !early.is_object() {
        return None;
    }

    let key = JsValue::from_str(url);
    let value = js_sys::Reflect::get(&early, &key).ok()?;

    if value.is_undefined() || value.is_null() {
        return None;
    }

    // Taken: a second request is a request.
    let _ = js_sys::Reflect::delete_property(early.unchecked_ref::<js_sys::Object>(), &key);

    let array = if let Ok(bytes) = value.clone().dyn_into::<js_sys::Uint8Array>() {
        bytes
    } else if let Ok(buffer) = value.dyn_into::<js_sys::ArrayBuffer>() {
        js_sys::Uint8Array::new(&buffer)
    } else {
        return None;
    };

    Some(array.to_vec())
}

/// What went wrong, in words: what the browser threw, or a word of ours.
fn failure(what: &str, value: &JsValue) -> Error {
    let detail = value
        .dyn_ref::<js_sys::Error>()
        .map(|error| String::from(error.message()))
        .or_else(|| value.as_string())
        .unwrap_or_else(|| "no reason given".to_owned());

    Error::platform(format!("{what}: {detail}"))
}

async fn get(
    id: u64,
    url: &str,
    options: &FetchOptions,
    state: &AtomicU8,
) -> Result<Response, Error> {
    let window =
        web_sys::window().ok_or_else(|| Error::platform("there is no window of a page"))?;
    let abort = web_sys::AbortController::new().map_err(|e| failure("the request", &e))?;
    if state.load(Ordering::Acquire) == CANCELLED {
        return Err(Error::platform("the request was cancelled"));
    }
    ABORTS.with(|aborts| {
        aborts.borrow_mut().insert(id, abort.clone());
    });
    let init = web_sys::RequestInit::new();

    init.set_signal(Some(&abort.signal()));

    // The browser follows redirects and keeps its own cache; this sets neither.
    let timer = start_timeout(&window, &abort, options);
    let outcome = request(&window, url, &init, options).await;

    if let Some((handle, _closure)) = timer {
        window.clear_timeout_with_handle(handle);
    }

    outcome
}

/// Aborts the request when the time of `options` has passed. The closure is kept as long as the
/// timer is.
fn start_timeout(
    window: &web_sys::Window,
    abort: &web_sys::AbortController,
    options: &FetchOptions,
) -> Option<(i32, Closure<dyn FnMut()>)> {
    let abort = abort.clone();
    let closure = Closure::<dyn FnMut()>::new(move || abort.abort());
    let milliseconds = options.timeout.as_millis().min(i32::MAX as u128) as i32;

    let handle = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            closure.as_ref().unchecked_ref(),
            milliseconds,
        )
        .ok()?;

    Some((handle, closure))
}

async fn request(
    window: &web_sys::Window,
    url: &str,
    init: &web_sys::RequestInit,
    options: &FetchOptions,
) -> Result<Response, Error> {
    let promise = window.fetch_with_str_and_init(url, init);
    let reply = JsFuture::from(promise)
        .await
        .map_err(|e| failure("the request failed (a network error, a refusal by the server's CORS rules, or the time ran out)", &e))?;
    let response: web_sys::Response = reply
        .dyn_into()
        .map_err(|_| Error::platform("the browser gave no response"))?;

    if !response.ok() {
        return Err(Error::platform(format!(
            "the server answered {}",
            response.status()
        )));
    }

    let body = read_body(&response, options.max_body_bytes).await?;

    Ok(Response {
        body,
        url: response.url(),
    })
}

/// The body, read as it comes, so that more than `limit` bytes is never held.
async fn read_body(response: &web_sys::Response, limit: u64) -> Result<Vec<u8>, Error> {
    let Some(stream) = response.body() else {
        return Ok(Vec::new());
    };

    let reader: web_sys::ReadableStreamDefaultReader = stream
        .get_reader()
        .dyn_into()
        .map_err(|_| Error::platform("the body of the response cannot be read"))?;
    let mut body: Vec<u8> = Vec::new();

    loop {
        let chunk = JsFuture::from(reader.read())
            .await
            .map_err(|e| failure("the body was not read", &e))?;

        let finished = js_sys::Reflect::get(&chunk, &JsValue::from_str("done"))
            .ok()
            .and_then(|done| done.as_bool())
            .unwrap_or(true);

        if finished {
            return Ok(body);
        }

        let value = js_sys::Reflect::get(&chunk, &JsValue::from_str("value"))
            .map_err(|e| failure("the body was not read", &e))?;
        let bytes = value
            .dyn_into::<js_sys::Uint8Array>()
            .map_err(|_| Error::platform("the body chunk was not bytes"))?;
        let len = bytes.length() as usize;

        if (body.len() as u64).saturating_add(len as u64) > limit {
            let _ = reader.cancel();

            return Err(Error::platform(format!(
                "the response is larger than the limit of {limit} bytes"
            )));
        }

        let start = body.len();
        body.resize(start + len, 0);
        bytes.copy_to(&mut body[start..]);
    }
}
