//! The clipboard of a page. A page cannot read the system's clipboard when it likes: the browser gives the text of a
//! paste with its `paste` event, which the text field of the window takes (see `text_field`) before the turn that
//! handles the key of the paste. What the app copies is kept here and written to the system's clipboard
//! (`navigator.clipboard.writeText`), which the browser allows shortly after a key or a click of the person; where it
//! refuses (Safari, which allows it only inside the handler of the event), it stays the page's own.

use crate::Clipboard;
use elg_core::{Error, log_warning};
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct WebClipboard {
    /// The text that was last pasted into the page or copied by it.
    text: RefCell<Option<String>>,
}

impl WebClipboard {
    /// Keeps the text that the browser gave with a paste.
    pub(super) fn received(&self, text: String) {
        *self.text.borrow_mut() = Some(text);
    }
}

impl Clipboard for WebClipboard {
    fn text(&self) -> Result<Option<String>, Error> {
        Ok(self.text.borrow().clone())
    }

    fn set_text(&self, text: &str) -> Result<(), Error> {
        use wasm_bindgen::JsCast;

        *self.text.borrow_mut() = Some(text.to_owned());

        let Some(window) = web_sys::window() else {
            return Ok(());
        };

        // `navigator.clipboard` is `undefined` outside secure contexts, and web-sys returns it
        // unchecked, so calling `.write_text()` on it would throw a JS TypeError and abort wasm.
        if !window.is_secure_context() {
            log_warning(
                "clipboard: navigator.clipboard is unavailable outside a secure context; keeping text in-page",
            );
            return Ok(());
        }

        let clipboard = js_sys::Reflect::get(&window.navigator(), &"clipboard".into())
            .ok()
            .and_then(|value| value.dyn_into::<web_sys::Clipboard>().ok());

        let Some(clipboard) = clipboard else {
            log_warning("clipboard: navigator.clipboard is unavailable; keeping text in-page");
            return Ok(());
        };

        let written = wasm_bindgen_futures::JsFuture::from(clipboard.write_text(text));

        wasm_bindgen_futures::spawn_local(async move {
            if written.await.is_err() {
                log_warning(
                    "clipboard: the browser kept the copied text from the system's clipboard; it is the page's",
                );
            }
        });

        Ok(())
    }
}
