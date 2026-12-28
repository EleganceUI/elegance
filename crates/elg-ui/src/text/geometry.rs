//! Where the characters of an input are, for code that places something by them or moves the caret itself.

use crate::text::field_state::{FieldState, Shared};
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use elg_geometry::{Point, Rect};
use elg_reactive::State;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// Says where the characters of an input are: make one, give it to a [`TextField`](crate::TextField) or a
/// [`TextArea`](crate::TextArea), and ask it from event handlers. Copies are of the same input, and it lasts as long as
/// a [`State`] that is made in its place.
///
/// It answers for the text that the input has now, in the room that the last layout gave it. Asking does not depend
/// on it. While views are laid out or updated there is no answer.
#[derive(Clone, Copy)]
pub struct TextGeometry {
    input: State<Option<Input>>,
}

/// The input that a geometry was given to.
#[derive(Clone)]
struct Input {
    id: ElementId,
    state: Weak<RefCell<FieldState>>,
}

impl Default for TextGeometry {
    #[track_caller]
    fn default() -> Self {
        Self::new()
    }
}

impl TextGeometry {
    #[track_caller]
    pub fn new() -> Self {
        Self {
            input: State::new(None),
        }
    }

    /// Where the character at `byte` of the text is in the window, also where it is scrolled out of sight: as high as
    /// its line, and with no width at the end of a line. A view in the text is one character. `None` while no input
    /// that is laid out has this.
    pub fn rect_at(&self, byte: usize) -> Option<Rect> {
        self.ask(|input, tree, id| {
            let shift = tree.drawn_shift(id);
            let (begins, width) = input.character_at(byte)?;

            Some(Rect {
                x: begins.x + shift.x + width.min(0.0),
                y: begins.y + shift.y,
                width: width.abs(),
                height: begins.height,
            })
        })
    }

    /// The place in the text that is nearest to `point` of the window, as a byte offset: where a press there puts the
    /// caret. `None` while no input that is laid out has this.
    pub fn byte_at(&self, point: Point) -> Option<usize> {
        self.ask(|input, tree, id| {
            input
                .is_laid_out()
                .then(|| input.byte_at(tree.map_to_local(id, point)))
        })
    }

    fn ask<R>(
        &self,
        answer: impl FnOnce(&FieldState, &TreeRef, ElementId) -> Option<R>,
    ) -> Option<R> {
        if !self.input.is_alive() {
            return None;
        }

        let Input { id, state } = self.input.peek()?;
        let state = state.upgrade()?;
        // An input that is laid out asks for the format of its text, which has nothing to ask here then.
        let mut input = state.try_borrow_mut().ok()?;
        let tree = input.tree.as_ref().and_then(WeakTreeRef::upgrade)?;

        // The same goes for what is told while views are laid out or updated, such as a selection that was cut back.
        if tree.is_in_use() {
            return None;
        }

        input.bring_up_to_date();

        answer(&input, &tree, id)
    }

    /// It is of the input `id` from now on.
    pub(crate) fn attach(&self, id: ElementId, state: &Shared) {
        self.input.set_unconditional(Some(Input {
            id,
            state: Rc::downgrade(state),
        }));
    }

    /// The input does not have it any more. One that was given to another input in the meantime stays with that.
    pub(crate) fn detach(&self, state: &Shared) {
        let is_of_it = self.input.is_alive()
            && self.input.peek_with(|input| {
                input
                    .as_ref()
                    .is_some_and(|input| std::ptr::eq(input.state.as_ptr(), Rc::as_ptr(state)))
            });

        if is_of_it {
            self.input.set_unconditional(None);
        }
    }
}
