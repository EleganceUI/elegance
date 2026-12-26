//! The clipboard that views read from and write to, which the window the views are in connects to the
//! system's.

use crate::environment::{EnvironmentKey, EnvironmentValues};
pub use elg_platform::ClipboardImage;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// Where clipboard data is read from and put: the system clipboard of a window.
pub trait ClipboardBackend {
    /// The text on the clipboard; none where there is none.
    fn text(&self) -> Option<String>;

    fn set_text(&self, text: &str);

    /// The HTML fragment on the clipboard; none where there is none or the backend lacks HTML.
    fn html(&self) -> Option<String> {
        None
    }

    /// Puts `html` on the clipboard, optionally with a plain-text fallback `alt_text`.
    fn set_html(&self, _html: &str, _alt_text: Option<&str>) {}

    /// The RGBA image on the clipboard; none where there is none or the backend lacks images.
    fn image(&self) -> Option<ClipboardImage> {
        None
    }

    /// Puts an RGBA `image` on the clipboard.
    fn set_image(&self, _image: &ClipboardImage) {}

    /// The list of file paths on the clipboard; none where there are none or unsupported.
    fn files(&self) -> Option<Vec<PathBuf>> {
        None
    }

    /// Puts a list of file `paths` on the clipboard.
    fn set_files(&self, _paths: &[PathBuf]) {}

    /// Clears the clipboard.
    fn clear(&self) {}
}

/// The clipboard of the window that the views below are in. Copies share it. It is not connected to
/// anything until the window does, and reads nothing and writes nowhere until then.
#[derive(Clone, Default)]
pub struct ClipboardHandle {
    backend: Rc<RefCell<Option<Rc<dyn ClipboardBackend>>>>,
}

impl ClipboardHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Connects it to `backend`, instead of what it was connected to.
    pub fn connect(&self, backend: Rc<dyn ClipboardBackend>) {
        *self.backend.borrow_mut() = Some(backend);
    }

    pub fn is_connected(&self) -> bool {
        self.backend.borrow().is_some()
    }

    /// The text on the clipboard.
    pub fn text(&self) -> Option<String> {
        let backend = self.backend.borrow().clone()?;

        backend.text()
    }

    /// Puts `text` on the clipboard.
    pub fn set_text(&self, text: &str) {
        let backend = self.backend.borrow().clone();

        if let Some(backend) = backend {
            backend.set_text(text);
        }
    }

    /// The HTML fragment on the clipboard.
    pub fn html(&self) -> Option<String> {
        let backend = self.backend.borrow().clone()?;

        backend.html()
    }

    /// Puts `html` on the clipboard, optionally with a plain-text fallback `alt_text`.
    pub fn set_html(&self, html: &str, alt_text: Option<&str>) {
        let backend = self.backend.borrow().clone();

        if let Some(backend) = backend {
            backend.set_html(html, alt_text);
        }
    }

    /// The RGBA image on the clipboard.
    pub fn image(&self) -> Option<ClipboardImage> {
        let backend = self.backend.borrow().clone()?;

        backend.image()
    }

    /// Puts an RGBA `image` on the clipboard.
    pub fn set_image(&self, image: &ClipboardImage) {
        let backend = self.backend.borrow().clone();

        if let Some(backend) = backend {
            backend.set_image(image);
        }
    }

    /// The file paths on the clipboard.
    pub fn files(&self) -> Option<Vec<PathBuf>> {
        let backend = self.backend.borrow().clone()?;

        backend.files()
    }

    /// Puts a list of file `paths` on the clipboard.
    pub fn set_files(&self, paths: &[PathBuf]) {
        let backend = self.backend.borrow().clone();

        if let Some(backend) = backend {
            backend.set_files(paths);
        }
    }

    /// Clears the clipboard.
    pub fn clear(&self) {
        let backend = self.backend.borrow().clone();

        if let Some(backend) = backend {
            backend.clear();
        }
    }
}

/// The clipboard of the window of the views below.
pub struct ClipboardKey;

impl EnvironmentKey for ClipboardKey {
    type Value = ClipboardHandle;

    const NAME: &'static str = "elg.clipboard";

    fn default_value(_: &EnvironmentValues) -> ClipboardHandle {
        ClipboardHandle::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RichPad {
        text: RefCell<Option<String>>,
        html: RefCell<Option<String>>,
        image: RefCell<Option<ClipboardImage>>,
        files: RefCell<Option<Vec<PathBuf>>>,
    }

    impl ClipboardBackend for RichPad {
        fn text(&self) -> Option<String> {
            self.text.borrow().clone()
        }

        fn set_text(&self, text: &str) {
            *self.text.borrow_mut() = Some(text.to_owned());
        }

        fn html(&self) -> Option<String> {
            self.html.borrow().clone()
        }

        fn set_html(&self, html: &str, alt_text: Option<&str>) {
            *self.html.borrow_mut() = Some(html.to_owned());
            *self.text.borrow_mut() = alt_text.map(str::to_owned);
        }

        fn image(&self) -> Option<ClipboardImage> {
            self.image.borrow().clone()
        }

        fn set_image(&self, image: &ClipboardImage) {
            *self.image.borrow_mut() = Some(image.clone());
        }

        fn files(&self) -> Option<Vec<PathBuf>> {
            self.files.borrow().clone()
        }

        fn set_files(&self, paths: &[PathBuf]) {
            *self.files.borrow_mut() = Some(paths.to_vec());
        }

        fn clear(&self) {
            *self.text.borrow_mut() = None;
            *self.html.borrow_mut() = None;
            *self.image.borrow_mut() = None;
            *self.files.borrow_mut() = None;
        }
    }

    #[test]
    fn clipboard_handle_round_trips_text_html_image_files_and_clear() {
        let handle = ClipboardHandle::new();

        // Disconnected handle returns None and ignores writes.
        assert_eq!(handle.text(), None);
        assert_eq!(handle.html(), None);
        assert_eq!(handle.image(), None);
        assert_eq!(handle.files(), None);
        handle.set_text("ignored");

        let pad = Rc::new(RichPad::default());
        handle.connect(pad);

        handle.set_html("<b>hello</b>", Some("hello"));
        assert_eq!(handle.html().as_deref(), Some("<b>hello</b>"));
        assert_eq!(handle.text().as_deref(), Some("hello"));

        let image = ClipboardImage::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
        handle.set_image(&image);
        assert_eq!(handle.image(), Some(image));

        let files = vec![PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.txt")];
        handle.set_files(&files);
        assert_eq!(handle.files(), Some(files));

        handle.clear();
        assert_eq!(handle.text(), None);
        assert_eq!(handle.html(), None);
        assert_eq!(handle.image(), None);
        assert_eq!(handle.files(), None);
    }
}
