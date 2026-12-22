//! What the listeners of the page and the platform share: the events that wait for a turn, and the
//! way to ask for one.

use super::clipboard::WebClipboard;
use crate::Event;
use crate::web::queue::EventQueue;
use std::cell::RefCell;
use std::rc::Rc;

/// The events of the page that the next turn takes. A listener only puts an event here: it never
/// runs a turn, because it may be called while one runs (focusing an element calls the listeners
/// of `focus` at once).
#[derive(Default)]
pub(super) struct Shared {
    queue: RefCell<EventQueue>,
    /// The page's clipboard, which the text fields of its windows give the text of a paste.
    clipboard: Rc<WebClipboard>,
}

impl Shared {
    /// Keeps `event` for the next turn and asks for one.
    pub(super) fn push(&self, event: Event) {
        self.queue.borrow_mut().push(event);

        request_turn();
    }

    pub(super) fn pop(&self) -> Option<Event> {
        self.queue.borrow_mut().pop()
    }

    pub(super) fn clipboard(&self) -> Rc<WebClipboard> {
        self.clipboard.clone()
    }
}

thread_local! {
    // The page has one thread, so the one place that runs turns is found here, which is how the
    // waker, a function that must be `Send`, can reach it.
    static TURN: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Says what asking for a turn does.
pub(super) fn set_turn_hook(hook: Rc<dyn Fn()>) {
    TURN.with(|turn| *turn.borrow_mut() = Some(hook));
}

/// Clears the turn hook once the loop ends so closures are not retained.
pub(super) fn clear_turn_hook() {
    TURN.with(|turn| *turn.borrow_mut() = None);
}

/// Asks for a turn of the loop: something happened that it must see. A call before the loop runs,
/// or after it has ended, does nothing.
pub fn request_turn() {
    // The hook is taken out first, so that it can set another while it runs.
    let hook = TURN.with(|turn| turn.borrow().clone());

    if let Some(hook) = hook {
        hook();
    }
}
