//! The place in a view that floating content was opened at, which it stays at as what is there moves: that of a menu
//! at the pointer, or of a popover at a place in a text.

use crate::tree::{ElementId, TreeRef};
use elg_core::{AppCode, run_app_code};
use elg_geometry::{Point, Rect};
use elg_reactive::untrack;
use std::cell::Cell;
use std::rc::Rc;

/// Says where in its view the place is now, from the top left corner of the view, or that it is gone. A point is a
/// place with no size.
pub(crate) type Follow = Rc<dyn Fn() -> Option<Rect>>;

/// Where in a view its floating content was opened, for content that is near a place in it and not near the view.
#[derive(Clone)]
pub(crate) struct OpenedAt {
    /// What the place moves with: the view, or the innermost scroll view in it that has the place in it.
    pub on: ElementId,
    /// Where it is from the top left corner of what is in `on`, which is scrolled with that.
    from: Point,
    /// Asked for the place instead, by a view that moves what is in it by itself.
    follow: Option<Follow>,
    /// The content is for the view, and only near this point of it: it is in sight for as long as the view is.
    pub of_the_view: bool,
    /// Where it was when `follow` last knew.
    last: Rc<Cell<Rect>>,
}

impl OpenedAt {
    /// At `from` in the view `on`, for all of the view.
    pub fn for_view(on: ElementId, from: Point) -> Self {
        Self {
            on,
            from,
            follow: None,
            of_the_view: true,
            last: Rc::new(Cell::new(point(from))),
        }
    }

    /// At `from` in the view `on`, and then where `follow` says.
    pub fn followed(on: ElementId, from: Point, follow: Follow) -> Self {
        Self {
            follow: Some(follow),
            of_the_view: false,
            ..Self::for_view(on, from)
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
    /// is drawn moved by `scrolled`. `None` when the view that moves what is in it says that what was there is gone.
    pub fn now(&self, corner: Point, scrolled: Point) -> Option<Rect> {
        let at = match &self.follow {
            Some(follow) => self.followed_to(follow)?,
            None => point(self.from).translated(scrolled.x, scrolled.y),
        };

        Some(at.translated(corner.x, corner.y))
    }

    /// The same, and where it was last when it is gone, for the content until that is closed.
    pub fn place(&self, corner: Point, scrolled: Point) -> Rect {
        self.now(corner, scrolled)
            .unwrap_or_else(|| self.last.get().translated(corner.x, corner.y))
    }

    /// What `follow` says. It is app code: when it panics, that is reported, and the place is where it was.
    fn followed_to(&self, follow: &Follow) -> Option<Rect> {
        let mut now = Some(self.last.get());

        run_app_code(AppCode::Layout, || now = untrack(|| follow()));

        let now = now.filter(|at| {
            [at.x, at.y, at.width, at.height]
                .iter()
                .all(|v| v.is_finite())
        });

        if let Some(at) = now {
            self.last.set(at);
        }

        now
    }
}

/// The place that is only a point.
pub(crate) fn point(at: Point) -> Rect {
    Rect::new(at.x, at.y, 0.0, 0.0)
}
