//! The small symbols that built-in views use: a check mark, the chevrons and the symbols of window
//! controls, glyphs of the
//! built-in icon set.

use crate::ext::TextExt;
use crate::graphics::image::Image;
use crate::text::font::{Font, Weight};
use crate::view::{IntoView, View};

/// A symbol of the built-in views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Check,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl Icon {
    fn name(self) -> &'static str {
        match self {
            Self::Check => "phosphor.check",
            Self::ChevronLeft => "phosphor.caret-left",
            Self::ChevronRight => "phosphor.caret-right",
            Self::ChevronDown => "phosphor.caret-down",
            Self::ChevronUp => "phosphor.caret-up",
            Self::Minimize => "phosphor.minus",
            Self::Maximize => "phosphor.square",
            Self::Restore => "phosphor.copy-simple",
            Self::Close => "phosphor.x",
        }
    }
}

/// The symbol at `size` points in `weight`.
pub fn icon(icon: Icon, size: f32, weight: Weight) -> View {
    Image::system(icon.name())
        .into_view()
        .font(Font::platform(size, weight))
}
