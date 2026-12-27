//! An in-memory clipboard stand-in for headless tests, implementing both [`elg_ui::ClipboardBackend`]
//! and [`elg_platform::Clipboard`].

use elg_core::Error;
use elg_platform::{Clipboard, ClipboardImage};
use elg_ui::ClipboardBackend;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

/// An in-memory clipboard that never touches the operating system clipboard.
///
/// It records every plain-text write made through [`ClipboardBackend::set_text`] or
/// [`Clipboard::set_text`], supports rich formats (HTML, RGBA images, and file lists), and allows
/// tests to inject clipboard failures via [`set_fails`](Self::set_fails).
#[derive(Default)]
pub struct FakeClipboard {
    text: RefCell<Option<String>>,
    written: RefCell<Vec<String>>,
    html: RefCell<Option<String>>,
    image: RefCell<Option<ClipboardImage>>,
    files: RefCell<Option<Vec<PathBuf>>>,
    fails: Cell<bool>,
}

impl FakeClipboard {
    /// Creates an empty in-memory clipboard.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a clipboard pre-populated with plain text.
    pub fn with_text(text: impl Into<String>) -> Self {
        let clipboard = Self::new();

        clipboard.set_text(text);

        clipboard
    }

    /// The plain text currently on the clipboard.
    pub fn text(&self) -> Option<String> {
        self.text.borrow().clone()
    }

    /// Seeds the clipboard with plain text without adding to [`written`](Self::written).
    pub fn set_text(&self, text: impl Into<String>) {
        *self.text.borrow_mut() = Some(text.into());
        *self.html.borrow_mut() = None;
        *self.image.borrow_mut() = None;
        *self.files.borrow_mut() = None;
    }

    /// Plain-text values written by views or windows, in order.
    pub fn written(&self) -> Vec<String> {
        self.written.borrow().clone()
    }

    /// Clears the recorded write history while leaving the current clipboard contents intact.
    pub fn clear_written(&self) {
        self.written.borrow_mut().clear();
    }

    /// The HTML fragment currently on the clipboard.
    pub fn html(&self) -> Option<String> {
        self.html.borrow().clone()
    }

    /// Seeds the clipboard with an HTML fragment and optional plain-text fallback.
    pub fn set_html(&self, html: impl Into<String>, alt_text: Option<&str>) {
        *self.html.borrow_mut() = Some(html.into());
        *self.text.borrow_mut() = alt_text.map(str::to_owned);
        *self.image.borrow_mut() = None;
        *self.files.borrow_mut() = None;
    }

    /// The RGBA image currently on the clipboard.
    pub fn image(&self) -> Option<ClipboardImage> {
        self.image.borrow().clone()
    }

    /// Seeds the clipboard with an RGBA image.
    pub fn set_image(&self, image: ClipboardImage) {
        *self.image.borrow_mut() = Some(image);
        *self.text.borrow_mut() = None;
        *self.html.borrow_mut() = None;
        *self.files.borrow_mut() = None;
    }

    /// The file paths currently on the clipboard.
    pub fn files(&self) -> Option<Vec<PathBuf>> {
        self.files.borrow().clone()
    }

    /// Seeds the clipboard with file paths.
    pub fn set_files(&self, paths: Vec<PathBuf>) {
        *self.files.borrow_mut() = Some(paths);
        *self.text.borrow_mut() = None;
        *self.html.borrow_mut() = None;
        *self.image.borrow_mut() = None;
    }

    /// Clears all formats currently on the clipboard.
    pub fn clear(&self) {
        *self.text.borrow_mut() = None;
        *self.html.borrow_mut() = None;
        *self.image.borrow_mut() = None;
        *self.files.borrow_mut() = None;
    }

    /// When `true`, [`Clipboard`] operations return a platform error instead of reading or writing.
    pub fn set_fails(&self, fails: bool) {
        self.fails.set(fails);
    }

    /// Whether [`Clipboard`] operations are currently configured to fail.
    pub fn fails(&self) -> bool {
        self.fails.get()
    }
}

impl ClipboardBackend for FakeClipboard {
    fn text(&self) -> Option<String> {
        if self.fails.get() {
            return None;
        }

        self.text.borrow().clone()
    }

    fn set_text(&self, text: &str) {
        if self.fails.get() {
            return;
        }

        self.written.borrow_mut().push(text.to_owned());
        FakeClipboard::set_text(self, text);
    }

    fn html(&self) -> Option<String> {
        if self.fails.get() {
            return None;
        }

        self.html.borrow().clone()
    }

    fn set_html(&self, html: &str, alt_text: Option<&str>) {
        if self.fails.get() {
            return;
        }

        FakeClipboard::set_html(self, html, alt_text);
    }

    fn image(&self) -> Option<ClipboardImage> {
        if self.fails.get() {
            return None;
        }

        self.image.borrow().clone()
    }

    fn set_image(&self, image: &ClipboardImage) {
        if self.fails.get() {
            return;
        }

        FakeClipboard::set_image(self, image.clone());
    }

    fn files(&self) -> Option<Vec<PathBuf>> {
        if self.fails.get() {
            return None;
        }

        self.files.borrow().clone()
    }

    fn set_files(&self, paths: &[PathBuf]) {
        if self.fails.get() {
            return;
        }

        FakeClipboard::set_files(self, paths.to_vec());
    }

    fn clear(&self) {
        if self.fails.get() {
            return;
        }

        FakeClipboard::clear(self);
    }
}

impl Clipboard for FakeClipboard {
    fn text(&self) -> Result<Option<String>, Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        Ok(self.text.borrow().clone())
    }

    fn set_text(&self, text: &str) -> Result<(), Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        self.written.borrow_mut().push(text.to_owned());
        FakeClipboard::set_text(self, text);

        Ok(())
    }

    fn html(&self) -> Result<Option<String>, Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        Ok(self.html.borrow().clone())
    }

    fn set_html(&self, html: &str, alt_text: Option<&str>) -> Result<(), Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        FakeClipboard::set_html(self, html, alt_text);

        Ok(())
    }

    fn image(&self) -> Result<Option<ClipboardImage>, Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        Ok(self.image.borrow().clone())
    }

    fn set_image(&self, image: &ClipboardImage) -> Result<(), Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        FakeClipboard::set_image(self, image.clone());

        Ok(())
    }

    fn files(&self) -> Result<Option<Vec<PathBuf>>, Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        Ok(self.files.borrow().clone())
    }

    fn set_files(&self, paths: &[PathBuf]) -> Result<(), Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        FakeClipboard::set_files(self, paths.to_vec());

        Ok(())
    }

    fn clear(&self) -> Result<(), Error> {
        if self.fails.get() {
            return Err(Error::platform("the fake clipboard is closed"));
        }

        FakeClipboard::clear(self);

        Ok(())
    }
}
