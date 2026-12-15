//! Small helpers for the page: its window and document, and errors made of what a call of the
//! browser threw.

use elg_core::{Error, ErrorKind};
use wasm_bindgen::{JsCast, JsValue};

/// An error that says what the browser said.
pub(super) fn js_error(what: &str, value: JsValue) -> Error {
    let detail = value
        .as_string()
        .or_else(|| {
            value
                .dyn_ref::<js_sys::Error>()
                .map(|error| String::from(error.message()))
        })
        .unwrap_or_else(|| format!("{value:?}"));

    Error::new(ErrorKind::Platform, format!("{what}: {detail}"))
}

pub(super) fn window() -> Result<web_sys::Window, Error> {
    web_sys::window().ok_or_else(|| Error::new(ErrorKind::Platform, "there is no window of a page"))
}

pub(super) fn document() -> Result<web_sys::Document, Error> {
    window()?
        .document()
        .ok_or_else(|| Error::new(ErrorKind::Platform, "the page has no document"))
}

/// The ratio of device pixels to points of the page, which is 1 where the browser says nothing
/// usable.
pub(super) fn device_pixel_ratio() -> f32 {
    let ratio = web_sys::window().map_or(1.0, |window| window.device_pixel_ratio());

    if ratio.is_finite() && ratio > 0.0 {
        ratio as f32
    } else {
        1.0
    }
}

/// Whether the tab is hidden from the user.
pub(super) fn tab_hidden() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .is_some_and(|document| document.hidden())
}
