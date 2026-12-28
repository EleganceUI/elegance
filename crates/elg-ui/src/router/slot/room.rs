//! The room that pages slide across: what is free around the slot, as far as what is beside it and what cuts it off. A
//! page that slid in the frame of the slot alone would be cut off at the padding around it.

use crate::layout::Layout;
use crate::tree::{ElementId, TreeRef};
use elg_geometry::Rect;

/// Views that only touch are not over each other.
const TOUCH: f32 = 0.5;

/// The views that a slot is in, from the inside out, as far as the one that cuts off what is in it.
#[derive(Default)]
pub(super) struct Surroundings {
    levels: Vec<Level>,
    /// Whether the last one cuts off what is in it.
    is_cut_off: bool,
}

struct Level {
    around: ElementId,
    /// The view in it that the slot is in.
    inside: ElementId,
    /// What else it shows.
    beside: Vec<ElementId>,
}

impl Surroundings {
    /// What is around `slot` now. Reads the kinds of the elements, which cannot be done as they are laid out or drawn.
    pub(super) fn of(tree: &TreeRef, slot: ElementId) -> Self {
        let mut found = Self::default();
        let mut inside = slot;
        let mut next = tree.parent(slot);

        while let Some(around) = next {
            next = tree.parent(around);

            // It has no frame, and what is in it is seen beside what is around it.
            if tree.is_flattened_by_layouts(around) {
                continue;
            }

            found.levels.push(Level {
                around,
                inside,
                beside: shown_beside(tree, around, inside),
            });
            inside = around;

            if tree.clips_drawing(around) {
                found.is_cut_off = true;

                break;
            }
        }

        found
    }

    /// The room, where `slot` is laid out.
    pub(super) fn area(&self, layout: &Layout<'_>, slot: ElementId) -> Rect {
        let own_shift = layout.drawn_shift(slot);
        let frame = |id: ElementId| {
            let shift = layout.drawn_shift(id);

            layout
                .frame_of(id)
                .translated(shift.x - own_shift.x, shift.y - own_shift.y)
        };
        let mut room = Room::of(layout.frame_of(slot));

        for level in &self.levels {
            let inside = frame(level.inside);

            for beside in &level.beside {
                if !room.stop_at(inside, frame(*beside)) {
                    return room.area();
                }
            }

            room.grow(frame(level.around));
        }

        let area = room.area();

        match self.levels.last() {
            Some(last) if self.is_cut_off => {
                let seen = area.intersection(frame(last.around));

                if seen.is_empty() { area } else { seen }
            }
            _ => area,
        }
    }
}

/// What `around` shows beside `inside`, without what is only space.
fn shown_beside(tree: &TreeRef, around: ElementId, inside: ElementId) -> Vec<ElementId> {
    let active = tree.active_children(around);
    let inactive: Vec<ElementId> = tree
        .children(around)
        .into_iter()
        .filter(|child| !active.contains(child))
        .collect();

    tree.layout(|layout| {
        let mut shown = layout.layout_children(around);

        shown.retain(|id| *id != inside && !inactive.contains(id) && !layout.is_spacer(*id));

        shown
    })
}

/// One side of the room.
struct Side {
    at: f32,
    /// How far it can be, where something is.
    end: Option<f32>,
}

impl Side {
    fn new(at: f32) -> Self {
        Self { at, end: None }
    }
}

struct Room {
    left: Side,
    top: Side,
    right: Side,
    bottom: Side,
}

impl Room {
    fn of(frame: Rect) -> Self {
        Self {
            left: Side::new(frame.min_x()),
            top: Side::new(frame.min_y()),
            right: Side::new(frame.max_x()),
            bottom: Side::new(frame.max_y()),
        }
    }

    /// Has the room end at `beside`, which is on one side of `inside`. False where it is over it, as a background is.
    fn stop_at(&mut self, inside: Rect, beside: Rect) -> bool {
        if beside.is_empty() {
            return true;
        }

        let shares_rows =
            beside.min_y() < inside.max_y() - TOUCH && beside.max_y() > inside.min_y() + TOUCH;
        let shares_columns =
            beside.min_x() < inside.max_x() - TOUCH && beside.max_x() > inside.min_x() + TOUCH;

        match (shares_rows, shares_columns) {
            (true, true) => return false,
            (true, false) if beside.min_x() > inside.min_x() => {
                nearer(&mut self.right, beside.min_x(), f32::min);
            }
            (true, false) => nearer(&mut self.left, beside.max_x(), f32::max),
            // Also what is at a corner is above or below.
            (false, _) if beside.min_y() > inside.min_y() => {
                nearer(&mut self.bottom, beside.min_y(), f32::min);
            }
            (false, _) => nearer(&mut self.top, beside.max_y(), f32::max),
        }

        true
    }

    /// Takes in what is free of `around`.
    fn grow(&mut self, around: Rect) {
        if around.is_empty() {
            return;
        }

        further(&mut self.left, around.min_x(), f32::min, f32::max);
        further(&mut self.top, around.min_y(), f32::min, f32::max);
        further(&mut self.right, around.max_x(), f32::max, f32::min);
        further(&mut self.bottom, around.max_y(), f32::max, f32::min);
    }

    fn area(&self) -> Rect {
        Rect::new(
            self.left.at,
            self.top.at,
            self.right.at - self.left.at,
            self.bottom.at - self.top.at,
        )
    }
}

/// Has `side` end at `end`, where nothing nearer has it end.
fn nearer(side: &mut Side, end: f32, inner: fn(f32, f32) -> f32) {
    side.end = Some(side.end.map_or(end, |known| inner(known, end)));
}

/// Moves `side` out to `to`, as far as it can be. What is there already is kept.
fn further(side: &mut Side, to: f32, outer: fn(f32, f32) -> f32, inner: fn(f32, f32) -> f32) {
    let to = side.end.map_or(to, |end| inner(to, end));

    side.at = outer(side.at, to);
}
