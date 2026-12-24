//! The place that a menu at the pointer was opened at, which it stays at as what is there moves.

use crate::tree::{ElementId, TreeRef};
use elg_geometry::Point;

/// Where in a view its floating content was opened, for content that is near a point and not near the view.
#[derive(Clone, Copy)]
pub(crate) struct OpenedAt {
    /// What the place moves with: the view, or the innermost scroll view in it that has the place in it.
    pub on: ElementId,
    /// Where it is from the top left corner of what is in `on`, which is scrolled with that.
    from: Point,
    /// The content is for the view, and only near this point of it: it is in sight for as long as the view is.
    pub of_the_view: bool,
}

impl OpenedAt {
    /// At `from` in the view `on`, for all of the view.
    pub fn for_view(on: ElementId, from: Point) -> Self {
        Self {
            on,
            from,
            of_the_view: true,
        }
    }

    /// At `location` in the view `id`, in the coordinates that the view was laid out in, on what is there.
    pub fn pointer(tree: &TreeRef, id: ElementId, location: Point) -> Option<Self> {
        let on = tree
            .hit_test(id, location)
            .into_iter()
            .rfind(|hit| tree.scrolls_content(*hit))
            .unwrap_or(id);
        let shift = tree.drawn_shift(id);
        let corner = tree.drawn_frame(on)?;
        let scrolled = tree.content_offset(on);
        let from = Point::new(
            location.x + shift.x - corner.x - scrolled.x,
            location.y + shift.y - corner.y - scrolled.y,
        );

        Some(Self {
            of_the_view: false,
            ..Self::for_view(on, from)
        })
    }

    /// Where it is in the window as it is drawn, where the top left corner of `on` is at `corner` and what is in it
    /// is drawn moved by `scrolled`.
    pub fn place(&self, corner: Point, scrolled: Point) -> Point {
        Point::new(
            corner.x + scrolled.x + self.from.x,
            corner.y + scrolled.y + self.from.y,
        )
    }
}
