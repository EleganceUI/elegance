//! What the user did last, for what opens by it after the event is over.

use std::cell::Cell;

thread_local! {
    static WAS_KEY: Cell<bool> = const { Cell::new(false) };
}

/// Notes that the user pressed a key, or did something with the pointer.
pub(crate) fn note(is_key: bool) {
    WAS_KEY.set(is_key);
}

/// Whether the user pressed a key last, and did nothing with the pointer since: what opens now is used with the keys.
pub(crate) fn was_key() -> bool {
    WAS_KEY.get()
}
