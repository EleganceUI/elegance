//! Browser desktop backend: opens external URLs via `window.open`, and the browser's file picker.

use super::dom::{self, js_error};
use super::picker;
use crate::desktop::{DesktopBackend, DialogKind, DialogRequest, Done};
use elg_core::{Error, log_warning};
use std::path::PathBuf;

/// Desktop services backed by the browser window.
#[derive(Debug, Default)]
pub struct WebDesktop;

impl DesktopBackend for WebDesktop {
    fn choose(&self, request: DialogRequest, done: Done<Vec<PathBuf>>) {
        let missing = match request.kind {
            // Where it opens is the browser's choice: a page cannot name a folder of the system.
            DialogKind::OpenFiles { multiple } => {
                return picker::choose(multiple, &request.filters, done);
            }
            DialogKind::SaveFile { .. } => "choose_save_file",
            DialogKind::Folders { .. } => "choose_folders",
        };

        log_warning(&format!(
            "{missing}: not supported on the web, where a page has no paths; nothing is chosen"
        ));

        done(Vec::new());
    }

    fn open_url(&self, url: &str) -> Result<(), Error> {
        let window = dom::window()?;

        window
            .open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer")
            .map(|_| ())
            .map_err(|error| js_error("could not open URL in browser", error))
    }

    fn end_session(&self) {
        picker::close();
    }
}
