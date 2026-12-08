//! Colours, colour filters and the other paint types the renderer draws with.

mod color;
mod matrix;

pub use color::{Color, linear_to_srgb, srgb_to_linear};
pub use matrix::ColorMatrix;
