//! What layout code reads.

use crate::tree::{ElementId, ElementKind};
use crate::view::LowerContext;
use elg_reactive::{Tracker, tracker};
use std::cell::Cell;
use std::rc::Rc;

/// Inserts the element that `make` makes of a tracker, for what its layout code reads: the element is laid out again
/// when any of that changes. Must be called while a scope is current, which owns the tracking.
pub(crate) fn insert_reading<K: ElementKind>(
    context: &LowerContext,
    make: impl FnOnce(Tracker) -> K,
) -> ElementId {
    let element: Rc<Cell<Option<ElementId>>> = Rc::default();
    let (tree, slot) = (context.tree().downgrade(), element.clone());
    let reads = tracker(move || {
        if let (Some(id), Some(tree)) = (slot.get(), tree.upgrade()) {
            tree.invalidate_layout(id);
        }
    });
    let id = context.tree().insert(make(reads));

    element.set(Some(id));

    id
}
