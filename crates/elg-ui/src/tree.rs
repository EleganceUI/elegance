//! The elements of one window, kept in an arena.
//!
//! An element is named by an [`ElementId`], which says which use of its slot it is, so an id of an
//! element that has gone is never taken for the element that took its place.
//!
//! The tree is shared (`TreeRef`), and every call on it borrows it for its own duration only. No
//! app code runs inside such a borrow: props are read before the element is changed, and what
//! leaves the tree, such as the behaviour of a removed element, is dropped after the borrow ends.

use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// Names an element. It is stale once the element is removed, and stays stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ElementId {
    index: u32,
    generation: u32,
}

/// What an element is and does. Layout, painting and hit testing are methods of it in the slices
/// that bring them.
pub trait ElementKind: Any {
    fn name(&self) -> &'static str;
}

struct Content {
    kind: Box<dyn ElementKind>,
    parent: Option<ElementId>,
    children: Vec<ElementId>,
}

struct Slot {
    generation: u32,
    content: Option<Content>,
}

/// The arena. Use it through a [`TreeRef`].
#[derive(Default)]
pub struct Tree {
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// How many event dispatches are going on.
    dispatching: u32,
    /// Removals asked for while dispatching.
    pending: Vec<ElementId>,
}

impl Tree {
    fn insert(&mut self, kind: Box<dyn ElementKind>) -> ElementId {
        let content = Content {
            kind,
            parent: None,
            children: Vec::new(),
        };

        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];

            slot.content = Some(content);

            return ElementId {
                index,
                generation: slot.generation,
            };
        }

        self.slots.push(Slot {
            generation: 0,
            content: Some(content),
        });

        ElementId {
            index: (self.slots.len() - 1) as u32,
            generation: 0,
        }
    }

    fn get(&self, id: ElementId) -> Option<&Content> {
        let slot = self.slots.get(id.index as usize)?;

        if slot.generation == id.generation {
            slot.content.as_ref()
        } else {
            None
        }
    }

    fn get_mut(&mut self, id: ElementId) -> Option<&mut Content> {
        let slot = self.slots.get_mut(id.index as usize)?;

        if slot.generation == id.generation {
            slot.content.as_mut()
        } else {
            None
        }
    }

    /// Takes `id` and everything below it out of the tree, children before their parents.
    fn take_subtree(&mut self, id: ElementId) -> Vec<Box<dyn ElementKind>> {
        let parent = self.get(id).and_then(|content| content.parent);

        if let Some(parent) = parent.and_then(|parent| self.get_mut(parent)) {
            parent.children.retain(|child| *child != id);
        }

        // Parents first, then reversed, so that every element comes after its descendants.
        let mut order = Vec::new();
        let mut stack = vec![id];

        while let Some(next) = stack.pop() {
            if let Some(content) = self.get(next) {
                stack.extend(content.children.iter().copied());
                order.push(next);
            }
        }

        let mut kinds = Vec::new();

        for id in order.into_iter().rev() {
            let slot = &mut self.slots[id.index as usize];

            if let Some(content) = slot.content.take() {
                kinds.push(content.kind);
                slot.generation = slot.generation.wrapping_add(1);
                self.free.push(id.index);
            }
        }

        kinds
    }
}

/// The tree of a window, shared by what mounts into it and what acts on it.
#[derive(Clone, Default)]
pub struct TreeRef(Rc<RefCell<Tree>>);

/// A tree that does not keep it alive.
#[derive(Clone)]
pub struct WeakTreeRef(Weak<RefCell<Tree>>);

impl WeakTreeRef {
    pub fn upgrade(&self) -> Option<TreeRef> {
        self.0.upgrade().map(TreeRef)
    }
}

impl TreeRef {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn downgrade(&self) -> WeakTreeRef {
        WeakTreeRef(Rc::downgrade(&self.0))
    }

    /// Adds an element that has no parent yet.
    pub fn insert(&self, kind: impl ElementKind) -> ElementId {
        self.0.borrow_mut().insert(Box::new(kind))
    }

    /// Whether the element is still in the tree.
    pub fn contains(&self, id: ElementId) -> bool {
        self.0.borrow().get(id).is_some()
    }

    /// How many elements the tree has.
    pub fn len(&self) -> usize {
        let tree = self.0.borrow();

        tree.slots.len() - tree.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn parent(&self, id: ElementId) -> Option<ElementId> {
        self.0.borrow().get(id)?.parent
    }

    /// The children of the element, in order; none for one that is gone.
    pub fn children(&self, id: ElementId) -> Vec<ElementId> {
        self.0
            .borrow()
            .get(id)
            .map(|content| content.children.clone())
            .unwrap_or_default()
    }

    /// What kind the element is; `None` for one that is gone.
    pub fn name(&self, id: ElementId) -> Option<&'static str> {
        self.0.borrow().get(id).map(|content| content.kind.name())
    }

    /// Makes `child` the last child of `parent`. Does nothing when either is gone or `child`
    /// already has a parent.
    pub fn attach(&self, parent: ElementId, child: ElementId) {
        let mut tree = self.0.borrow_mut();

        if tree.get(parent).is_none() || tree.get(child).is_none_or(|c| c.parent.is_some()) {
            return;
        }

        if let Some(content) = tree.get_mut(child) {
            content.parent = Some(parent);
        }

        if let Some(content) = tree.get_mut(parent) {
            content.children.push(child);
        }
    }

    /// Changes the element of kind `K` with `f`, and returns what `f` returns. `None` when the
    /// element is gone or is of another kind.
    ///
    /// `f` runs inside a borrow of the tree: it is for setting a property, and must not call back
    /// into the tree or run app code.
    pub fn with_kind_mut<K: ElementKind, R>(
        &self,
        id: ElementId,
        f: impl FnOnce(&mut K) -> R,
    ) -> Option<R> {
        let mut tree = self.0.borrow_mut();
        let kind: &mut dyn Any = tree.get_mut(id)?.kind.as_mut();

        kind.downcast_mut::<K>().map(f)
    }

    /// Removes the element and what is below it. While an event is dispatched this waits until
    /// the dispatch has ended.
    pub fn remove(&self, id: ElementId) {
        let kinds = {
            let mut tree = self.0.borrow_mut();

            if tree.dispatching > 0 {
                tree.pending.push(id);

                return;
            }

            tree.take_subtree(id)
        };

        // What the elements held is dropped outside the borrow.
        drop(kinds);
    }

    /// Marks the start of an event dispatch: elements are not removed until the guard is dropped.
    pub fn begin_dispatch(&self) -> DispatchGuard {
        self.0.borrow_mut().dispatching += 1;

        DispatchGuard { tree: self.clone() }
    }
}

/// While it lives, removals wait. See [`TreeRef::begin_dispatch`].
pub struct DispatchGuard {
    tree: TreeRef,
}

impl Drop for DispatchGuard {
    fn drop(&mut self) {
        let pending = {
            let mut tree = self.tree.0.borrow_mut();

            tree.dispatching -= 1;

            if tree.dispatching > 0 {
                return;
            }

            std::mem::take(&mut tree.pending)
        };

        for id in pending {
            self.tree.remove(id);
        }
    }
}
