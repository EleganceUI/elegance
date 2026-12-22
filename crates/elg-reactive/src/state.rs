//! Signals: values that effects and computed values can depend on.

use crate::arena::{self, Handle};
use crate::computed::Computed;
use crate::guards::{ReadRef, WriteRef};
use crate::runtime::{Kind, NodeId, try_with_runtime, with_runtime};
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;

pub(crate) struct StateInner<T> {
    id: NodeId,
    value: RefCell<T>,
}

impl<T> Drop for StateInner<T> {
    fn drop(&mut self) {
        let id = self.id;
        try_with_runtime(|rt| rt.dispose(id));
    }
}

/// A reactive value. It is `Copy`: a handle, so that it is in as many closures as need it. The
/// value lives as long as the view that made it: when the scope that was current ends, the value
/// is dropped and using the handle is a usage error. A state made with no scope current lives as
/// long as the thread. A handle cannot be sent to another thread.
///
/// Reading with [`get`](State::get) or [`with`](State::with) inside an effect or computed value
/// makes that effect depend on the state. Writing schedules the dependent effects, which run at
/// the next flush. Holding a borrow from [`with`](State::with) while writing the same state
/// panics.
///
/// ```compile_fail
/// let state = elg_reactive::State::new(1);
///
/// std::thread::spawn(move || state.get());
/// ```
pub struct State<T: 'static> {
    handle: Handle,
    // Not `Send` or `Sync`: the handle names a slot of the arena of one thread.
    _marker: PhantomData<*const T>,
}

impl<T: 'static> Clone for State<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for State<T> {}

impl<T: 'static> State<T> {
    /// A new state holding `value`; or, while a body whose states are kept runs again (a view's, see
    /// [`KeptStates`](crate::KeptStates)), the state it made here before, which keeps its value.
    #[track_caller]
    pub fn new(value: T) -> Self {
        crate::kept::kept_or(std::panic::Location::caller(), || Self::made(value))
    }

    /// A new state, whatever runs.
    fn made(value: T) -> Self {
        let id = with_runtime(|rt| rt.new_node(Kind::Signal, None, None, false));
        let inner = Rc::new(StateInner {
            id,
            value: RefCell::new(value),
        });

        Self {
            handle: arena::alloc(inner),
            _marker: PhantomData,
        }
    }

    #[track_caller]
    fn inner(&self) -> Rc<StateInner<T>> {
        arena::get(self.handle)
    }

    /// The state, or `None` once the scope that made it has ended.
    fn try_inner(&self) -> Option<Rc<StateInner<T>>> {
        arena::try_get(self.handle)
    }

    /// Ends the state now instead of when its scope ends. It and every copy of it are stale after
    /// this: reads are a usage error and writes do nothing. For a state made with
    /// [`without_scope`](crate::without_scope), which no scope ends.
    pub fn dispose(self) {
        arena::free(self.handle);
    }

    /// Whether the state is still there: its scope has not ended and it was not disposed.
    pub fn is_alive(&self) -> bool {
        self.try_inner().is_some()
    }

    /// The value held by reference, depending on it: `todos.read().is_empty()`, `*count.read()`.
    /// Drop the guard before writing the state.
    #[track_caller]
    pub fn read(&self) -> ReadRef<T> {
        let inner = self.inner();

        with_runtime(|rt| rt.track(inner.id));

        let value = inner
            .value
            .try_borrow()
            .unwrap_or_else(|_| elg_core::throw_usage("a state is read while it is being written"));

        // SAFETY: the borrow is of the cell inside `inner`, which the guard keeps alive.
        unsafe { ReadRef::borrowed(value, inner.clone()) }
    }

    /// The value held for changing: `*count.write() += 1`, `todos.write().push(todo)`. What read the
    /// state is told it changed when the guard is dropped, whether or not the value differs. A write
    /// while the value is held by [`read`](State::read) or [`with`](State::with) is a usage error, and so
    /// is one through a state that is not there any more.
    #[track_caller]
    pub fn write(&self) -> WriteRef<T> {
        let inner = self.inner();
        let value = inner.value.try_borrow_mut().unwrap_or_else(|_| {
            elg_core::throw_usage("a state is written while it is being read or written")
        });

        // SAFETY: the borrow is of the cell inside `inner`, which the guard keeps alive.
        unsafe { WriteRef::borrowed(value, inner.id, self.handle, inner.clone()) }
    }

    /// A value derived from this state, computed again when it changes:
    /// `.disabled(draft.map(String::is_empty))`.
    pub fn map<R: PartialEq + 'static>(&self, f: impl Fn(&T) -> R + 'static) -> Computed<R> {
        let state = *self;

        Computed::new(move || state.with(&f))
    }

    /// Reads the value through `f`, depending on it.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let inner = self.inner();

        with_runtime(|rt| rt.track(inner.id));

        let value = inner
            .value
            .try_borrow()
            .unwrap_or_else(|_| elg_core::throw_usage("a state is read while it is being written"));

        f(&value)
    }

    /// Reads the value through `f` without depending on it.
    pub fn peek_with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let inner = self.inner();
        let value = inner
            .value
            .try_borrow()
            .unwrap_or_else(|_| elg_core::throw_usage("a state is read while it is being written"));

        f(&value)
    }

    /// Changes the value in place. Always counts as a change, even if `f` changes nothing. If `f`
    /// panics the change is not announced.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let Some(inner) = self.try_inner() else {
            return;
        };

        {
            let mut value = inner.value.try_borrow_mut().unwrap_or_else(|_| {
                elg_core::throw_usage("a state is written while it is being read or written")
            });

            f(&mut value);
        }

        with_runtime(|rt| rt.notify_changed(inner.id));
    }

    /// Replaces the value and counts it as a change whether or not it differs. For types that
    /// cannot be compared; see [`set`](State::set) otherwise.
    pub fn set_unconditional(&self, value: T) {
        let Some(inner) = self.try_inner() else {
            return;
        };
        let old = {
            let mut guard = inner.value.try_borrow_mut().unwrap_or_else(|_| {
                elg_core::throw_usage("a state is written while it is being read or written")
            });

            std::mem::replace(&mut *guard, value)
        };

        drop(old);
        with_runtime(|rt| rt.notify_changed(inner.id));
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

impl<T: std::ops::Not<Output = T> + Clone + 'static> State<T> {
    /// Flips a `bool`, or anything with `!`.
    pub fn toggle(&self) {
        self.update(|value| *value = !value.clone());
    }
}

impl<T: PartialEq + 'static> State<T> {
    /// Replaces the value. Counts as a change only when the new value differs from the old one.
    pub fn set(&self, value: T) {
        let Some(inner) = self.try_inner() else {
            return;
        };

        {
            let current = inner.value.try_borrow().unwrap_or_else(|_| {
                elg_core::throw_usage("a state is written while it is being read or written")
            });

            if *current == value {
                return;
            }
        }

        self.set_unconditional(value);
    }
}

/// `count += 1` changes the state, as `count.update(|count| *count += 1)` does. A closure that
/// does it needs `count` to be `mut`, and it is `Copy`, so the closures each have their own.
impl<T: std::ops::AddAssign<U> + 'static, U> std::ops::AddAssign<U> for State<T> {
    fn add_assign(&mut self, amount: U) {
        self.update(|value| *value += amount);
    }
}

/// `count -= 1`; see the `+=` of a state.
impl<T: std::ops::SubAssign<U> + 'static, U> std::ops::SubAssign<U> for State<T> {
    fn sub_assign(&mut self, amount: U) {
        self.update(|value| *value -= amount);
    }
}

/// A state formats as the value it holds, which reads it as `with` does: where it is made, a text
/// that shows a state follows it.
impl<T: std::fmt::Display + 'static> std::fmt::Display for State<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.with(|value| value.fmt(f))
    }
}

/// Two handles are equal when they are the same state.
impl<T: 'static> PartialEq for State<T> {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}

impl<T: 'static> Eq for State<T> {}

/// A state formats as the value it holds, as `with` reads it.
impl<T: std::fmt::Debug + 'static> std::fmt::Debug for State<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.try_inner() {
            Some(_) => self.with(|value| value.fmt(f)),
            None => f.write_str("State(stale)"),
        }
    }
}
