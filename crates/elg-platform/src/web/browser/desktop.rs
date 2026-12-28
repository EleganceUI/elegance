//! Browser desktop backend: opens external URLs via `window.open`, and the browser's picker of files and folders.

use super::dom::{self, js_error};
use super::picker::{self, Pick};
use crate::desktop::{DesktopBackend, DialogKind, DialogRequest, Done};
use elg_core::{Error, log_warning};
use std::path::PathBuf;

/// Desktop services backed by the browser window.
#[derive(Debug, Default)]
pub struct WebDesktop;

impl DesktopBackend for WebDesktop {
    fn choose(&self, request: DialogRequest, done: Done<Vec<PathBuf>>) {
        // Where the picker opens is the browser's choice: a page cannot name a folder of the system.
        let pick = match request.kind {
            DialogKind::OpenFiles { multiple } => Pick::Files {
                multiple,
                filters: &request.filters,
            },
            DialogKind::Folders { .. } => Pick::Folder,
            DialogKind::SaveFile { .. } => {
                log_warning(
                    "choose_save_file: a page gets no path to save to from the browser; nothing is chosen",
                );

                return done(Vec::new());
            }
        };

        picker::choose(pick, done);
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
