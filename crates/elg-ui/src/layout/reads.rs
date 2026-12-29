//! What layout code reads.

use crate::tree::{ElementId, ElementKind};
use crate::view::LowerContext;
use elg_reactive::{Tracker, tracker};
use std::cell::Cell;
use std::rc::Rc;

/// What the layout code of an element reads: the element is laid out again when any of that changes.
pub(crate) struct Reads {
    tracker: Tracker,
    /// Nothing that is kept of the layout goes by what was read before.
    is_over: Cell<bool>,
}

impl Reads {
    /// Runs a step of the layout, which goes by what `f` reads as well as by what the steps before it read.
    pub(crate) fn read<R>(&self, f: impl FnOnce() -> R) -> R {
        if self.is_over.replace(false) {
            self.tracker.track(f)
        } else {
            self.tracker.track_also(f)
        }
    }

    /// The layout is worked out anew from here on, as its element was invalidated: what the next step reads takes the
    /// place of all that was read so far. It only makes a note of that, so that it can be said while the tree is busy.
    pub(crate) fn begin_anew(&self) {
        self.is_over.set(true);
    }
}

/// Inserts the element that `make` makes of what its layout code reads. Must be called while a scope is current, which
/// owns the tracking.
pub(crate) fn insert_reading<K: ElementKind>(
    context: &LowerContext,
    make: impl FnOnce(Reads) -> K,
) -> ElementId {
    let element: Rc<Cell<Option<ElementId>>> = Rc::default();
    let (tree, slot) = (context.tree().downgrade(), element.clone());
    let tracker = tracker(move || {
        if let (Some(id), Some(tree)) = (slot.get(), tree.upgrade()) {
            tree.invalidate_layout(id);
        }
    });
    let id = context.tree().insert(make(Reads {
        tracker,
        is_over: Cell::new(false),
    }));

    element.set(Some(id));

    id
}
