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
    /// Around the view that opened the menu that the key is for. It has no keys while that is open, but shortcuts are for it
    /// and it does commands.
    Behind,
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
        // An open menu has the keys though nothing in it has focus.
        let from = FloatingLayer::of_window(&self.tree, from)
            .and_then(|layer| layer.top_menu_panel())
            .unwrap_or(from);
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
            let place = if menu {
                KeyPlace::Behind
            } else {
                KeyPlace::Opener
            };
            let (there, around_there) = climb(&tree, element, place, tree.parent(top));

            // The app is around every window, and hears of a key once.
            around = around_there;

            route.extend(there);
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
/// around that. From the top of a popover or a menu it goes on with the layer that shows it, which closes it with Escape,
/// and then with the view that opened it.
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

        let opener = parent
            .and_then(|parent| FloatingLayer::of_window(tree, parent))
            .and_then(|layer| layer.opener_of(id));

        if let (Some((_, is_menu)), Some(layer)) = (opener, parent) {
            if !layers.contains(&layer) {
                inside.extend(target_in(layer, place));
                layers.push(layer);
            }

            if is_menu {
                place = KeyPlace::Behind;
            } else if place == KeyPlace::Window {
                place = KeyPlace::Opener;
            }
        }

        next = opener.map(|(element, _)| element).or(parent);
    }

    (inside, around)
}
