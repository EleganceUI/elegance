//! Where the content of a popup was opened from, which is in the tree of another window.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use std::rc::Rc;

/// The view that opened a popup. What a view inside of the popup does not do with a key can be done by what is around the
/// view that opened it, as if the popup were in there.
#[derive(Clone)]
pub struct OpenedFrom(Rc<Opener>);

struct Opener {
    tree: WeakTreeRef,
    element: ElementId,
    /// What the popup that the view is in was opened from.
    before: Option<OpenedFrom>,
    /// The popup is a menu, which has all keys but those that the app takes.
    menu: bool,
}

impl OpenedFrom {
    pub(crate) fn new(
        tree: &TreeRef,
        element: ElementId,
        before: Option<OpenedFrom>,
        menu: bool,
    ) -> Self {
        Self(Rc::new(Opener {
            tree: tree.downgrade(),
            element,
            before,
            menu,
        }))
    }

    /// The view with its tree, if both are still there: a popup is there for a moment after its view has gone.
    pub(crate) fn place(&self) -> Option<(TreeRef, ElementId)> {
        let tree = self.0.tree.upgrade()?;

        tree.contains(self.0.element)
            .then_some((tree, self.0.element))
    }

    pub(crate) fn before(&self) -> Option<OpenedFrom> {
        self.0.before.clone()
    }

    pub(crate) fn is_menu(&self) -> bool {
        self.0.menu
    }
}

/// What the popup that a view is in was opened from: none in the other windows.
pub struct OpenedFromKey;

impl EnvironmentKey for OpenedFromKey {
    type Value = Option<OpenedFrom>;

    const NAME: &'static str = "elg.opened_from";

    fn default_value(_: &EnvironmentValues) -> Option<OpenedFrom> {
        None
    }
}
