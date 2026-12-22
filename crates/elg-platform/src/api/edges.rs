//! The edges of a window that has no frame of the system's, where a press resizes it.

/// An edge or a corner of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeEdge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ResizeEdge {
    /// The shape of the mouse pointer over this edge.
    pub fn cursor(self) -> crate::Cursor {
        match self {
            Self::Top | Self::Bottom => crate::Cursor::ResizeVertical,
            Self::Left | Self::Right => crate::Cursor::ResizeHorizontal,
            Self::TopLeft | Self::BottomRight => crate::Cursor::ResizeNwse,
            Self::TopRight | Self::BottomLeft => crate::Cursor::ResizeNesw,
        }
    }
}

/// The width of the edges that resize a window with no frame, in points.
pub const RESIZE_MARGIN: f32 = 6.0;

/// The edge of a window of `size` (width, height, in points) that `point` is in, with the margin of
/// [`RESIZE_MARGIN`] around the window's inside; none for a point further in, or one that is not
/// finite or has no window to be in.
pub fn resize_edge_at(point: (f32, f32), size: (f32, f32)) -> Option<ResizeEdge> {
    let (x, y) = point;
    let (width, height) = size;

    if ![x, y, width, height].iter().all(|v| v.is_finite()) || width <= 0.0 || height <= 0.0 {
        return None;
    }

    if x < 0.0 || y < 0.0 || x >= width || y >= height {
        return None;
    }

    let left = x < RESIZE_MARGIN;
    let right = x >= width - RESIZE_MARGIN;
    let top = y < RESIZE_MARGIN;
    let bottom = y >= height - RESIZE_MARGIN;

    match (top, bottom, left, right) {
        (true, _, true, _) => Some(ResizeEdge::TopLeft),
        (true, _, _, true) => Some(ResizeEdge::TopRight),
        (_, true, true, _) => Some(ResizeEdge::BottomLeft),
        (_, true, _, true) => Some(ResizeEdge::BottomRight),
        (true, ..) => Some(ResizeEdge::Top),
        (_, true, ..) => Some(ResizeEdge::Bottom),
        (_, _, true, _) => Some(ResizeEdge::Left),
        (_, _, _, true) => Some(ResizeEdge::Right),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (200.0, 100.0);

    #[test]
    fn a_point_in_the_margin_is_on_the_edge_it_is_next_to_and_in_the_corner_on_two() {
        assert_eq!(resize_edge_at((100.0, 2.0), SIZE), Some(ResizeEdge::Top));
        assert_eq!(
            resize_edge_at((100.0, 99.0), SIZE),
            Some(ResizeEdge::Bottom)
        );
        assert_eq!(resize_edge_at((0.0, 50.0), SIZE), Some(ResizeEdge::Left));
        assert_eq!(resize_edge_at((199.5, 50.0), SIZE), Some(ResizeEdge::Right));
        assert_eq!(resize_edge_at((1.0, 1.0), SIZE), Some(ResizeEdge::TopLeft));
        assert_eq!(
            resize_edge_at((198.0, 3.0), SIZE),
            Some(ResizeEdge::TopRight)
        );
        assert_eq!(
            resize_edge_at((2.0, 98.0), SIZE),
            Some(ResizeEdge::BottomLeft)
        );
        assert_eq!(
            resize_edge_at((199.0, 99.0), SIZE),
            Some(ResizeEdge::BottomRight)
        );
    }

    #[test]
    fn a_point_further_in_or_outside_or_not_a_number_is_on_no_edge() {
        assert_eq!(resize_edge_at((100.0, 50.0), SIZE), None);
        assert_eq!(resize_edge_at((RESIZE_MARGIN, RESIZE_MARGIN), SIZE), None);
        assert_eq!(resize_edge_at((-1.0, 50.0), SIZE), None);
        assert_eq!(resize_edge_at((200.0, 50.0), SIZE), None);
        assert_eq!(resize_edge_at((f32::NAN, 1.0), SIZE), None);
        assert_eq!(resize_edge_at((1.0, 1.0), (0.0, 0.0)), None);
    }

    #[test]
    fn each_edge_has_the_cursor_that_points_along_the_way_it_resizes() {
        use crate::Cursor;

        assert_eq!(ResizeEdge::Top.cursor(), Cursor::ResizeVertical);
        assert_eq!(ResizeEdge::Right.cursor(), Cursor::ResizeHorizontal);
        assert_eq!(ResizeEdge::TopLeft.cursor(), Cursor::ResizeNwse);
        assert_eq!(ResizeEdge::BottomRight.cursor(), Cursor::ResizeNwse);
        assert_eq!(ResizeEdge::TopRight.cursor(), Cursor::ResizeNesw);
        assert_eq!(ResizeEdge::BottomLeft.cursor(), Cursor::ResizeNesw);
    }
}
