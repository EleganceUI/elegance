//! The system clipboard through `arboard` (text, HTML, RGBA images, and file lists).

use crate::{Clipboard, ClipboardImage};
use elg_core::{Error, ErrorKind};
use std::borrow::Cow;
use std::cell::{RefCell, RefMut};
use std::path::PathBuf;

/// The system clipboard through arboard, made when it is first used: that may fail where there is no
/// display, and the contents are served by the process that set them on X11/Wayland, so it is kept.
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

    fn html(&self) -> Result<Option<String>, Error> {
        match self.open()?.get().html() {
            Ok(html) => Ok(Some(html)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(Error::platform(format!(
                "could not read HTML from the clipboard: {error}"
            ))),
        }
    }

    fn set_html(&self, html: &str, alt_text: Option<&str>) -> Result<(), Error> {
        self.open()?.set().html(html, alt_text).map_err(|error| {
            Error::platform(format!("could not set HTML on the clipboard: {error}"))
        })
    }

    fn image(&self) -> Result<Option<ClipboardImage>, Error> {
        match self.open()?.get().image() {
            Ok(image) => {
                let width = u32::try_from(image.width)
                    .map_err(|_| Error::platform("clipboard image width exceeds u32"))?;
                let height = u32::try_from(image.height)
                    .map_err(|_| Error::platform("clipboard image height exceeds u32"))?;
                let pixels = image.bytes.into_owned();

                ClipboardImage::new(width, height, pixels)
                    .map(Some)
                    .map_err(|error| {
                        Error::platform(format!("clipboard returned invalid image data: {error}"))
                    })
            }
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(Error::platform(format!(
                "could not read image from the clipboard: {error}"
            ))),
        }
    }

    fn set_image(&self, image: &ClipboardImage) -> Result<(), Error> {
        if !image.is_valid() {
            return Err(Error::new(
                ErrorKind::Usage,
                "clipboard image has invalid dimensions or RGBA buffer length",
            ));
        }

        self.open()?
            .set()
            .image(arboard::ImageData {
                width: image.width as usize,
                height: image.height as usize,
                bytes: Cow::Borrowed(&image.pixels),
            })
            .map_err(|error| {
                Error::platform(format!("could not set image on the clipboard: {error}"))
            })
    }

    fn files(&self) -> Result<Option<Vec<PathBuf>>, Error> {
        match self.open()?.get().file_list() {
            Ok(paths) if paths.is_empty() => Ok(None),
            Ok(paths) => Ok(Some(paths)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(Error::platform(format!(
                "could not read files from the clipboard: {error}"
            ))),
        }
    }

    fn set_files(&self, paths: &[PathBuf]) -> Result<(), Error> {
        self.open()?.set().file_list(paths).map_err(|error| {
            Error::platform(format!("could not set files on the clipboard: {error}"))
        })
    }

    fn clear(&self) -> Result<(), Error> {
        self.open()?
            .clear()
            .map_err(|error| Error::platform(format!("could not clear the clipboard: {error}")))
    }
}
