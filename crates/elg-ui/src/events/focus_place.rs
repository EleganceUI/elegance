//! Where keyboard focus is or was, in a way that outlives the element that had it.

use crate::events::focus::is_stop;
use crate::tree::{ElementId, TreeRef};

/// The place of an element in the tree. It is still a place once the element is gone, among what was around it, and so
/// Tab goes on from it and not from the beginning.
#[derive(Debug, Clone)]
pub(crate) struct FocusPlace {
    element: ElementId,
    kind: Option<&'static str>,
    /// From the closest of what the element is in to the root.
    around: Vec<Around>,
}

/// One of the elements that a place is in, as it was.
#[derive(Debug, Clone)]
struct Around {
    id: ElementId,
    children: Vec<ElementId>,
    /// Which of the children the place is in.
    index: usize,
}

/// Where in what is around it a place is now.
struct Now {
    index: usize,
    /// What took the place of the child that was there: made since, between the same neighbours.
    instead: Option<ElementId>,
}

impl Around {
    fn now(&self, tree: &TreeRef) -> Now {
        let children = tree.children(self.id);
        let position = |id: &ElementId| children.iter().position(|child| child == id);

        if let Some(index) = position(&self.children[self.index]) {
            return Now {
                index,
                instead: None,
            };
        }

        // The closest ones on both sides that are still there, and how many there were in between.
        let before = (0..self.index)
            .rev()
            .find_map(|at| Some((at, position(&self.children[at])?)));
        let after = (self.index + 1..self.children.len())
            .find_map(|at| Some((at, position(&self.children[at])?)));
        let (old_start, start) = before.map_or((0, 0), |(old, now)| (old + 1, now + 1));
        let (old_end, end) = after.unwrap_or((self.children.len(), children.len()));
        let index = (start + self.index - old_start).min(end.max(start));

        Now {
            index,
            instead: (old_end - old_start == end.saturating_sub(start))
                .then(|| children.get(index).copied())
                .flatten(),
        }
    }
}

impl FocusPlace {
    pub(crate) fn of(tree: &TreeRef, element: ElementId) -> Self {
        let mut around = Vec::new();
        let mut inner = element;

        while let Some(id) = tree.parent(inner) {
            let children = tree.children(id);
            let Some(index) = children.iter().position(|child| *child == inner) else {
                break;
            };

            around.push(Around {
                id,
                children,
                index,
            });
            inner = id;
        }

        Self {
            element,
            kind: tree.name(element),
            around,
        }
    }

    /// Whether the place is in `scope`, or was.
    pub(crate) fn is_in(&self, scope: ElementId) -> bool {
        self.element == scope || self.around.iter().any(|around| around.id == scope)
    }

    /// What was made again where the element was, if it was: a view that is made again as something changes is the same
    /// one to who uses it. It is of the same kind, takes focus as well, and is as deep in what replaced the element or
    /// something that this was in.
    pub(crate) fn made_again(&self, tree: &TreeRef) -> Option<ElementId> {
        let level = self
            .around
            .iter()
            .position(|around| tree.contains(around.id))?;
        let mut element = self.around[level].now(tree).instead?;

        for around in self.around[..level].iter().rev() {
            let children = tree.children(element);

            if children.len() != around.children.len() {
                return None;
            }

            element = children[around.index];
        }

        let target = tree.event_target(element)?;

        (tree.name(element) == self.kind && is_stop(tree, element, &target)).then_some(element)
    }

    /// The stop that comes after the place, or before it, of those in `order`, which is that of the tree.
    pub(crate) fn next(
        &self,
        tree: &TreeRef,
        order: &[ElementId],
        forward: bool,
    ) -> Option<ElementId> {
        let there = tree.contains(self.element);
        let from = if there {
            path(tree, self.element)
        } else {
            let around = self.around.iter().find(|around| tree.contains(around.id))?;
            let mut path = path(tree, around.id);

            path.push(around.now(tree).index);

            path
        };
        let mut stops = order.iter().copied();

        if forward {
            stops.find(|stop| {
                let stop = path(tree, *stop);

                // What is where the element was comes next, and the element itself does not.
                if there { stop > from } else { stop >= from }
            })
        } else {
            stops.rfind(|stop| path(tree, *stop) < from)
        }
    }
}

/// The way from the root to the element, which is which child to go to each time. Such ways compare as the elements
/// come in the tree.
fn path(tree: &TreeRef, element: ElementId) -> Vec<usize> {
    let mut path = Vec::new();
    let mut inner = element;

    while let Some(id) = tree.parent(inner) {
        let index = tree.children(id).iter().position(|child| *child == inner);

        path.push(index.unwrap_or(0));
        inner = id;
    }

    path.reverse();

    path
}
