//! Geometry for Elegance: points, rectangles, layout types and vector paths.

mod path;
mod types;

pub use path::{FillRule, Path, Polyline, Segment};
pub use types::{
    Alignment, Axis, CornerRadii, EdgeInsets, Edges, HorizontalAlignment, PixelSize, Point,
    ProposedSize, Rect, Size, VerticalAlignment,
};
