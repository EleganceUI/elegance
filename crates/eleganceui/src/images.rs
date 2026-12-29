//! What can stand for a picture where the DSL takes one: `Image("star")`, `Image(asset!("logo.png"))`,
//! `Label("Settings", "gear")`. A name is an icon, a path is a file and bytes are encoded data.

use elg_reactive::{Binding, Computed, Signal, State};
use elg_ui::{Image, ImageSource, Prop};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Something that is a picture: an [`Image`], the name of an icon, a closure or a state that has one, a file, an
/// [`ImageSource`] or encoded data.
pub trait IntoImage {
    fn into_image(self) -> Image;
}

impl IntoImage for Image {
    fn into_image(self) -> Image {
        self
    }
}

/// The icon of that name.
impl IntoImage for &str {
    fn into_image(self) -> Image {
        Image::system(self)
    }
}

impl IntoImage for String {
    fn into_image(self) -> Image {
        Image::system(&self)
    }
}

impl IntoImage for &String {
    fn into_image(self) -> Image {
        Image::system(self)
    }
}

/// The icon of the name that it returns, which follows the state that it reads.
impl<F: Fn() -> R + 'static, R: Into<String>> IntoImage for F {
    fn into_image(self) -> Image {
        Image::system(self)
    }
}

macro_rules! names_that_follow {
    ($($t:ty),*) => {$(
        impl IntoImage for $t {
            fn into_image(self) -> Image {
                Image::system(self)
            }
        }
    )*};
}

names_that_follow!(
    Prop<String>,
    State<String>,
    Computed<String>,
    Binding<String>,
    Signal<String>
);

impl IntoImage for ImageSource {
    fn into_image(self) -> Image {
        Image::source(self)
    }
}

impl IntoImage for &Path {
    fn into_image(self) -> Image {
        Image::file(self)
    }
}

impl IntoImage for PathBuf {
    fn into_image(self) -> Image {
        Image::file(self)
    }
}

impl IntoImage for Arc<[u8]> {
    fn into_image(self) -> Image {
        Image::data(self)
    }
}

impl IntoImage for Vec<u8> {
    fn into_image(self) -> Image {
        Image::data(Arc::<[u8]>::from(self))
    }
}
