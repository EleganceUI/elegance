//! The clipboard of the system, for a window and the views in it.

use crate::window::WindowHandle;
use elg_platform::{Clipboard, ClipboardImage};
use elg_ui::ClipboardBackend;
use std::path::PathBuf;
use std::rc::Rc;

/// Reads and writes the clipboard for as long as the window is open.
pub(crate) struct WindowClipboard {
    window: WindowHandle,
}

impl WindowClipboard {
    pub(crate) fn new(window: WindowHandle) -> Self {
        Self { window }
    }

    /// What `read` finds, and a warning where the platform cannot read `what`.
    fn read<T, E: std::fmt::Display>(
        &self,
        what: &str,
        read: impl FnOnce(&Rc<dyn Clipboard>) -> Result<Option<T>, E>,
    ) -> Option<T> {
        read(&self.window.platform_clipboard()?).unwrap_or_else(|error| {
            elg_core::log_warning(&format!("could not read {what} the clipboard: {error}"));

            None
        })
    }

    fn write<E: std::fmt::Display>(
        &self,
        what: &str,
        write: impl FnOnce(&Rc<dyn Clipboard>) -> Result<(), E>,
    ) {
        if let Some(clipboard) = self.window.platform_clipboard()
            && let Err(error) = write(&clipboard)
        {
            elg_core::log_warning(&format!("could not {what} the clipboard: {error}"));
        }
    }
}

impl ClipboardBackend for WindowClipboard {
    fn text(&self) -> Option<String> {
        self.read("text from", |clipboard| clipboard.text())
    }

    fn set_text(&self, text: &str) {
        self.write("copy text to", |clipboard| clipboard.set_text(text));
    }

    fn html(&self) -> Option<String> {
        self.read("HTML from", |clipboard| clipboard.html())
    }

    fn set_html(&self, html: &str, alt_text: Option<&str>) {
        self.write("copy HTML to", |clipboard| {
            clipboard.set_html(html, alt_text)
        });
    }

    fn image(&self) -> Option<ClipboardImage> {
        self.read("an image from", |clipboard| clipboard.image())
    }

    fn set_image(&self, image: &ClipboardImage) {
        self.write("copy an image to", |clipboard| clipboard.set_image(image));
    }

    fn files(&self) -> Option<Vec<PathBuf>> {
        self.read("files from", |clipboard| clipboard.files())
    }

    fn set_files(&self, paths: &[PathBuf]) {
        self.write("copy files to", |clipboard| clipboard.set_files(paths));
    }

    fn clear(&self) {
        self.write("clear", |clipboard| clipboard.clear());
    }
}
