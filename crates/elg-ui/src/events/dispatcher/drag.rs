//! Collects the effective window drag areas of a tree in window points, matching
//! [`EventDispatcher::drags_window_at`](super::EventDispatcher::drags_window_at).

use crate::layout::Layout;
use crate::tree::{DragRegionRole, ElementId, TreeRef};
use elg_geometry::{Point, Rect};

/// Disjoint set of axis-aligned rectangles representing the effective draggable region.
#[derive(Default)]
struct Region {
    rects: Vec<Rect>,
}

impl Region {
    fn add(&mut self, rect: Rect) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }

        self.subtract(rect);
        self.rects.push(rect);
    }

    fn subtract(&mut self, cut: Rect) {
        if self.rects.is_empty() || cut.width <= 0.0 || cut.height <= 0.0 {
            return;
        }

        let mut next = Vec::with_capacity(self.rects.len());

        for rect in self.rects.drain(..) {
            subtract_rect(rect, cut, &mut next);
        }

        self.rects = next;
    }
}

/// Subtracts `cut` from `rect`, pushing up to four disjoint remaining rectangles into `out`.
fn subtract_rect(rect: Rect, cut: Rect, out: &mut Vec<Rect>) {
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = x0 + rect.width;
    let y1 = y0 + rect.height;

    let cx0 = cut.x.max(x0).min(x1);
    let cy0 = cut.y.max(y0).min(y1);
    let cx1 = (cut.x + cut.width).max(x0).min(x1);
    let cy1 = (cut.y + cut.height).max(y0).min(y1);

    if cx0 >= cx1 || cy0 >= cy1 {
        out.push(rect);

        return;
    }

    if cy0 > y0 {
        out.push(Rect::new(x0, y0, x1 - x0, cy0 - y0));
    }

    if cy1 < y1 {
        out.push(Rect::new(x0, cy1, x1 - x0, y1 - cy1));
    }

    if cx0 > x0 {
        out.push(Rect::new(x0, cy0, cx0 - x0, cy1 - cy0));
    }

    if cx1 < x1 {
        out.push(Rect::new(cx1, cy0, x1 - cx1, cy1 - cy0));
    }
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);

    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// Collects disjoint rectangles in window points where a press moves the window.
pub(super) fn collect(tree: &TreeRef, root: ElementId) -> Vec<Rect> {
    let mut borrowed = tree.borrow_mut();
    let mut layout = Layout::new(&mut borrowed);
    let mut region = Region::default();

    visit(
        &mut layout,
        root,
        Point::default(),
        None,
        false,
        &mut region,
    );

    region.rects
}

fn visit(
    layout: &mut Layout<'_>,
    id: ElementId,
    shift: Point,
    clip: Option<Rect>,
    inside_non_drag: bool,
    region: &mut Region,
) {
    let children = layout.children_seen(id, false);
    let Some((hidden, allows_hit, clips, covers_hit, fills_hit, offset, role, children)) = layout
        .with_kind(id, |kind| {
            (
                kind.is_hidden(),
                kind.allows_hit_testing(),
                kind.clips_hit_testing(),
                kind.covers_hit_frame(),
                kind.fills_hit_frame(),
                kind.content_offset(),
                kind.drag_region_role(),
                kind.hit_order(children),
            )
        })
    else {
        return;
    };

    if hidden || !allows_hit {
        return;
    }

    let drawn = layout.frame_of(id).translated(shift.x, shift.y);
    let clipped = match clip {
        Some(clip) => intersect(drawn, clip),
        None => drawn,
    };
    let is_spacer = children.is_empty() && layout.is_spacer(id);

    let child_block = match role {
        DragRegionRole::Drag => {
            region.add(clipped);

            false
        }
        DragRegionRole::Block => {
            region.subtract(clipped);

            true
        }
        DragRegionRole::BlockChildren => true,
        DragRegionRole::Pass => {
            if inside_non_drag && (covers_hit || (children.is_empty() && fills_hit && !is_spacer)) {
                region.subtract(clipped);
            }

            inside_non_drag
        }
    };

    let child_clip = if clips {
        if clipped.width <= 0.0 || clipped.height <= 0.0 {
            return;
        }

        Some(clipped)
    } else {
        clip
    };

    if children.is_empty() {
        return;
    }

    let mut ordered: Vec<(f32, ElementId)> = children
        .into_iter()
        .map(|child| (layout.z_index(child), child))
        .collect();

    ordered.sort_by(|a, b| a.0.total_cmp(&b.0));

    let child_shift = Point::new(shift.x + offset.x, shift.y + offset.y);

    for (_, child) in ordered {
        visit(layout, child, child_shift, child_clip, child_block, region);
    }
}
