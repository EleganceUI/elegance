//! The selected `Text` of a window: the one selectable text in which a press last started a
//! selection, until it is cleared.

use crate::environment::EnvironmentValues;
use crate::styles::theme::TintKey;
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use elg_paint::Color;
use std::cell::RefCell;
use std::rc::Rc;

/// What the window asks of its selected text.
pub(crate) trait Selectable {
    /// The text that is selected, if the selection is not empty.
    fn selected_text(&self) -> Option<String>;

    /// Selects all that a selection can take in. Whether the text is selected after that.
    fn select_all(&self) -> bool;

    /// Gives up the selection.
    fn clear(&self);
}

struct Selected {
    id: ElementId,
    text: Rc<dyn Selectable>,
}

/// Which text of a window is selected. Copies share it. It does not keep the tree alive.
#[derive(Clone)]
pub struct SelectionSlot {
    current: Rc<RefCell<Option<Selected>>>,
    tree: WeakTreeRef,
}

impl SelectionSlot {
    pub(crate) fn new(tree: &TreeRef) -> Self {
        Self {
            current: Rc::default(),
            tree: tree.downgrade(),
        }
    }

    /// The text that is selected, if it is still in the tree.
    pub fn selected(&self) -> Option<ElementId> {
        let id = self.current.borrow().as_ref()?.id;

        self.tree.upgrade()?.contains(id).then_some(id)
    }

    /// Makes the text `id` the one that is selected, and clears the one that was, if it is another.
    pub(crate) fn begin(&self, id: ElementId, text: Rc<dyn Selectable>) {
        let previous = self.current.borrow_mut().replace(Selected { id, text });

        if let Some(previous) = previous
            && previous.id != id
        {
            previous.text.clear();

            self.repaint(previous.id);
        }
    }

    /// Forgets the text `id`, which has cleared its selection itself.
    pub(crate) fn forget(&self, id: ElementId) {
        let mut current = self.current.borrow_mut();

        if current.as_ref().is_some_and(|selected| selected.id == id) {
            *current = None;
        }
    }

    /// Clears the selection of the selected text. Returns whether there was one.
    pub fn clear(&self) -> bool {
        let Some(selected) = self.current.borrow_mut().take() else {
            return false;
        };

        selected.text.clear();

        self.repaint(selected.id);

        true
    }

    /// The text that is selected, as it would be copied: none when the window has no selected text
    /// that is still there, or its selection is empty.
    pub fn copy_text(&self) -> Option<String> {
        self.selected()?;

        let text = self.current.borrow().as_ref()?.text.clone();

        text.selected_text()
    }

    /// Selects all of the selected text, if the window has one. Returns whether it has.
    pub fn select_all(&self) -> bool {
        let Some(id) = self.selected() else {
            return false;
        };

        let Some(text) = self.current.borrow().as_ref().map(|s| s.text.clone()) else {
            return false;
        };

        let selected = text.select_all();

        if selected {
            self.repaint(id);
        }

        selected
    }

    /// Lets go of a selected text that is no longer in the tree.
    pub(crate) fn release_gone(&self) {
        if self.selected().is_none() {
            *self.current.borrow_mut() = None;
        }
    }

    fn repaint(&self, id: ElementId) {
        if let Some(tree) = self.tree.upgrade() {
            tree.invalidate_paint(id);
        }
    }
}

/// The colour of a selection of text: the tint, at the opacity of selections.
pub(crate) fn selection_color(environment: &EnvironmentValues) -> Color {
    let tint = environment.get::<TintKey>();

    Color {
        a: tint.a * environment.token_opacity("classic.opacity.selection.text"),
        ..tint
    }
}
