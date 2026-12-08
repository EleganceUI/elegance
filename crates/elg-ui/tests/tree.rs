//! The arena of elements: ids that go stale, removal of a subtree, and removal during dispatch.

use elg_ui::{ElementId, ElementKind, TreeRef};

struct Label {
    value: i32,
}

impl ElementKind for Label {
    fn name(&self) -> &'static str {
        "Label"
    }
}

struct Container;

impl ElementKind for Container {
    fn name(&self) -> &'static str {
        "Container"
    }
}

fn value_of(tree: &TreeRef, id: ElementId) -> Option<i32> {
    tree.with_kind_mut::<Label, _>(id, |label| label.value)
}

#[test]
fn an_id_of_an_element_that_is_gone_stays_stale_when_its_slot_is_used_again() {
    let tree = TreeRef::new();
    let old = tree.insert(Label { value: 5 });

    tree.remove(old);

    assert!(!tree.contains(old));
    assert_eq!(value_of(&tree, old), None);

    // The slot is used again by another element, which the old id is not.
    let new = tree.insert(Label { value: 9 });

    assert_ne!(new, old);
    assert!(!tree.contains(old));
    assert_eq!(value_of(&tree, old), None);
    assert_eq!(value_of(&tree, new), Some(9));

    // Everything asked of the gone element answers as for nothing, and does nothing.
    assert_eq!(tree.parent(old), None);
    assert!(tree.children(old).is_empty());
    assert_eq!(tree.name(old), None);

    tree.attach(new, old);
    tree.remove(old);

    assert!(tree.contains(new));
    assert!(tree.children(new).is_empty());
}

#[test]
fn an_element_of_another_kind_is_not_changed_as_a_label() {
    let tree = TreeRef::new();
    let container = tree.insert(Container);

    assert_eq!(value_of(&tree, container), None);
    assert_eq!(tree.name(container), Some("Container"));
}

#[test]
fn removing_an_element_removes_what_is_below_it_and_leaves_its_siblings() {
    let tree = TreeRef::new();
    let group = tree.insert(Container);
    let kept = tree.insert(Label { value: 1 });
    let removed = tree.insert(Container);
    let below = tree.insert(Label { value: 2 });

    tree.attach(group, kept);
    tree.attach(group, removed);
    tree.attach(removed, below);

    // Attaching what has a parent already does nothing.
    tree.attach(kept, below);

    assert_eq!(tree.children(kept), vec![]);

    tree.remove(removed);

    assert_eq!(tree.children(group), vec![kept]);
    assert!(!tree.contains(below));
    assert!(tree.contains(kept));
    assert_eq!(tree.parent(kept), Some(group));
    assert_eq!(tree.len(), 2);
}

#[test]
fn removals_during_a_dispatch_wait_until_it_has_ended() {
    let tree = TreeRef::new();
    let root = tree.insert(Container);
    let child = tree.insert(Label { value: 1 });

    tree.attach(root, child);

    let guard = tree.begin_dispatch();
    let nested = tree.begin_dispatch();

    tree.remove(root);

    // The elements are still there, as whatever is dispatched to may be one of them.
    assert!(tree.contains(root));
    assert!(tree.contains(child));
    assert_eq!(tree.len(), 2);

    drop(nested);

    assert!(tree.contains(root));

    drop(guard);

    assert!(!tree.contains(root));
    assert!(!tree.contains(child));
    assert_eq!(tree.len(), 0);
}

#[test]
fn what_an_element_holds_is_dropped_after_the_tree_is_free_again() {
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Notes {
        tree: TreeRef,
        seen: Rc<RefCell<Vec<usize>>>,
    }

    impl ElementKind for Notes {
        fn name(&self) -> &'static str {
            "Notes"
        }
    }

    impl Drop for Notes {
        fn drop(&mut self) {
            // The tree can be asked while the element is dropped: it is not borrowed then.
            self.seen.borrow_mut().push(self.tree.len());
        }
    }

    let tree = TreeRef::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let id = tree.insert(Notes {
        tree: tree.clone(),
        seen: seen.clone(),
    });

    tree.remove(id);

    assert_eq!(*seen.borrow(), vec![0]);
}

#[test]
fn what_is_where_may_have_changed_when_elements_come_go_or_change_size_and_not_when_only_paint_does()
 {
    let tree = TreeRef::new();
    let parent = tree.insert(Container);
    let child = tree.insert(Label { value: 1 });

    tree.take_layout_changed();

    // Added.
    tree.attach(parent, child);

    assert!(tree.take_layout_changed());
    assert!(!tree.take_layout_changed(), "asking clears it");

    // Only what is drawn differs.
    tree.invalidate_paint(child);

    assert!(!tree.take_layout_changed());

    // Its size may be different.
    tree.invalidate_layout(child);

    assert!(tree.take_layout_changed());

    // Gone.
    tree.remove(child);

    assert!(tree.take_layout_changed());
}
