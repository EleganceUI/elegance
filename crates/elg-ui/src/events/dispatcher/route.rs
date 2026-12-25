//! The way of a key: from the view with focus out to what is around the window.

use super::*;
use crate::floating::floating_layer::FloatingLayer;

/// Where a handler is that a key comes by.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyPlace {
    /// In the window that the key is for.
    Window,
    /// Around the view that opened the popover that the key is for.
    Opener,
    /// Around the window: what the app does with keys.
    Around,
}

/// A handler that a key comes by. It can be in the tree of another window than the one that the key is for.
pub(super) struct KeyTarget {
    pub tree: TreeRef,
    pub target: EventTarget,
    pub place: KeyPlace,
}

impl EventDispatcher {
    /// The handlers that a key comes by, from the inside out: those of the view with focus and of what is around it, or
    /// with nothing focused of the root, and then on from the view that opened the popup.
    pub(super) fn key_route(&self) -> Vec<KeyTarget> {
        let from = self.focus.focused().unwrap_or(self.root);
        let around = self.tree.parent(self.root);
        let (mut route, mut around) = climb(&self.tree, from, KeyPlace::Window, around);
        let mut opened_from = self.opened_from.clone();
        let mut menu = false;

        while let Some(opener) = opened_from {
            let Some((tree, element)) = opener.place() else {
                break;
            };

            menu |= opener.is_menu();

            let top = window_top(&tree, element);
            let (there, around_there) = climb(&tree, element, KeyPlace::Opener, tree.parent(top));

            // The app is around every window, and hears of a key once.
            if !around_there.is_empty() {
                around = around_there;
            }

            if !menu {
                route.extend(there);
            }

            opened_from = opener.before();
        }

        route.extend(around);

        route
    }
}

/// The outermost layer that `element` is in, which is that of the window, or what is at the top where there is none.
fn window_top(tree: &TreeRef, element: ElementId) -> ElementId {
    let up: Vec<ElementId> = std::iter::successors(Some(element), |id| tree.parent(*id)).collect();

    up.iter()
        .rev()
        .find(|id| FloatingLayer::of_window(tree, **id).is_some())
        .or(up.last())
        .copied()
        .unwrap_or(element)
}

/// The handlers of `from` and of what is around it, up to `end`, which are in `place`, and those of `end` and of what is
/// around that. From the top of a popover it goes on with the layer that closes it with Escape, which is that of the
/// window also for one that a container shows, and then with the view that opened it.
fn climb(
    tree: &TreeRef,
    from: ElementId,
    mut place: KeyPlace,
    end: Option<ElementId>,
) -> (Vec<KeyTarget>, Vec<KeyTarget>) {
    let (mut inside, mut around) = (Vec::new(), Vec::new());
    let mut layers = Vec::new();
    let mut next = Some(from);
    let target_in = |id, place| {
        Some(KeyTarget {
            tree: tree.clone(),
            target: tree.event_target(id)?,
            place,
        })
    };

    while let Some(id) = next {
        let parent = tree.parent(id);

        if Some(id) == end {
            place = KeyPlace::Around;
        }

        // It had its turn with the popover that was on the way.
        if !layers.contains(&id) {
            let targets = if place == KeyPlace::Around {
                &mut around
            } else {
                &mut inside
            };

            targets.extend(target_in(id, place));
        }

        let layer = parent.and_then(|parent| FloatingLayer::of_window(tree, parent));
        let opener = layer.as_ref().and_then(|layer| layer.opener_of(id));

        if opener.is_some()
            && let Some(layer) = layer.and_then(|layer| layer.closer())
        {
            if !layers.contains(&layer) {
                inside.extend(target_in(layer, place));
                layers.push(layer);
            }

            if place == KeyPlace::Window {
                place = KeyPlace::Opener;
            }
        }

        next = opener.or(parent);
    }

    (inside, around)
}
