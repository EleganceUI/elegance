//! The system clipboard through `arboard`.

use crate::Clipboard;
use elg_core::Error;
use std::cell::{RefCell, RefMut};

/// The system clipboard through arboard, made when it is first used: that may fail where there is no
/// display, and the text is served by the process that set it, so it is kept.
#[derive(Default)]
pub(super) struct WinitClipboard {
    inner: RefCell<Option<arboard::Clipboard>>,
}

impl WinitClipboard {
    /// The clipboard of arboard, made if it was not.
    fn open(&self) -> Result<RefMut<'_, arboard::Clipboard>, Error> {
        let mut inner = self.inner.borrow_mut();

        if inner.is_none() {
            let made = arboard::Clipboard::new().map_err(|error| {
                Error::platform(format!("could not open the clipboard: {error}"))
            })?;

            *inner = Some(made);
        }

        Ok(RefMut::map(inner, |inner| {
            inner.as_mut().expect("made above")
        }))
    }
}

impl Clipboard for WinitClipboard {
    fn text(&self) -> Result<Option<String>, Error> {
        match self.open()?.get_text() {
            Ok(text) => Ok(Some(text)),
            // Nothing, or something that is not text, is no text.
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(Error::platform(format!(
                "could not read the clipboard: {error}"
            ))),
        }
    }

    fn set_text(&self, text: &str) -> Result<(), Error> {
        self.open()?
            .set_text(text)
            .map_err(|error| Error::platform(format!("could not set the clipboard: {error}")))
    }
}
