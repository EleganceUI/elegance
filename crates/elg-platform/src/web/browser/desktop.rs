//! Browser desktop backend: opens external URLs via `window.open`.

use super::dom::{self, js_error};
use crate::desktop::DesktopBackend;
use elg_core::Error;

/// Desktop services backed by the browser window.
#[derive(Debug, Default)]
pub struct WebDesktop;

impl DesktopBackend for WebDesktop {
    fn open_url(&self, url: &str) -> Result<(), Error> {
        let window = dom::window()?;

        window
            .open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer")
            .map(|_| ())
            .map_err(|error| js_error("could not open URL in browser", error))
    }
}
