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

/// Information about the browser's current display screen, if available.
pub(super) fn current_monitor() -> Option<crate::MonitorInfo> {
    let window = web_sys::window()?;
    let scale = device_pixel_ratio();

    let (bounds, work_area) = match window.screen() {
        Ok(screen) => {
            let width = screen.width().unwrap_or(0).max(0) as f32;
            let height = screen.height().unwrap_or(0).max(0) as f32;
            let avail_width = screen.avail_width().unwrap_or(width as i32).max(0) as f32;
            let avail_height = screen.avail_height().unwrap_or(height as i32).max(0) as f32;

            (
                elg_geometry::Rect::new(0.0, 0.0, width, height),
                elg_geometry::Rect::new(0.0, 0.0, avail_width, avail_height),
            )
        }
        Err(_) => {
            let width = window
                .inner_width()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .max(0.0) as f32;
            let height = window
                .inner_height()
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .max(0.0) as f32;
            let rect = elg_geometry::Rect::new(0.0, 0.0, width, height);

            (rect, rect)
        }
    };

    Some(crate::MonitorInfo {
        name: None,
        bounds,
        work_area,
        scale_factor: scale,
        refresh_rate_millihertz: None,
        is_primary: true,
    })
}
