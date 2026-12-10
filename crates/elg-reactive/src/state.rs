//! Signals: values that effects and computed values can depend on.

use crate::runtime::{Kind, NodeId, try_with_runtime, with_runtime};
use std::cell::RefCell;
use std::rc::Rc;

struct StateInner<T> {
    id: NodeId,
    value: RefCell<T>,
}

impl<T> Drop for StateInner<T> {
    fn drop(&mut self) {
        let id = self.id;
        try_with_runtime(|rt| rt.dispose(id));
    }
}

/// A reactive value. Clones share the value; it lives as long as any clone does.
///
/// Reading with [`get`](State::get) or [`with`](State::with) inside an effect or computed value
/// makes that effect depend on the state. Writing schedules the dependent effects, which run at
/// the next flush. Holding a borrow from [`with`](State::with) while writing the same state
/// panics.
pub struct State<T: 'static> {
    inner: Rc<StateInner<T>>,
}

impl<T: 'static> Clone for State<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T: 'static> State<T> {
    /// A new state holding `value`.
    pub fn new(value: T) -> Self {
        let id = with_runtime(|rt| rt.new_node(Kind::Signal, None, None, false));
        Self {
            inner: Rc::new(StateInner {
                id,
                value: RefCell::new(value),
            }),
        }
    }

    /// Reads the value through `f`, depending on it.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        with_runtime(|rt| rt.track(self.inner.id));
        f(&self.inner.value.borrow())
    }

    /// Reads the value through `f` without depending on it.
    pub fn peek_with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.inner.value.borrow())
    }

    /// Changes the value in place. Always counts as a change, even if `f` changes nothing. If `f`
    /// panics the change is not announced.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        f(&mut self.inner.value.borrow_mut());
        with_runtime(|rt| rt.notify_changed(self.inner.id));
    }

    /// Replaces the value and counts it as a change whether or not it differs. For types that
    /// cannot be compared; see [`set`](State::set) otherwise.
    pub fn set_unconditional(&self, value: T) {
        let old = std::mem::replace(&mut *self.inner.value.borrow_mut(), value);
        drop(old);
        with_runtime(|rt| rt.notify_changed(self.inner.id));
    }
}

impl<T: Clone + 'static> State<T> {
    /// A copy of the value, depending on it.
    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    /// A copy of the value without depending on it.
    pub fn peek(&self) -> T {
        self.peek_with(T::clone)
    }
}

impl<T: PartialEq + 'static> State<T> {
    /// Replaces the value. Counts as a change only when the new value differs from the old one.
    pub fn set(&self, value: T) {
        if *self.inner.value.borrow() == value {
            return;
        }
        self.set_unconditional(value);
    }
}

/// A state formats as the value it holds, which reads it as `with` does: where it is made, a text
/// that shows a state follows it.
impl<T: std::fmt::Display + 'static> std::fmt::Display for State<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.with(|value| value.fmt(f))
    }
}
