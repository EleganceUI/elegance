//! The borrows that `read` and `write` give: a value held by reference for as long as the guard lives.

use crate::arena::{self, Handle};
use crate::runtime::{NodeId, try_with_runtime};
use std::any::Any;
use std::cell::{Ref, RefMut};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

enum Held<T: 'static> {
    /// A borrow of the value of a state. The borrow is declared before its owner, so it ends first.
    Borrowed {
        value: Ref<'static, T>,
        _owner: Rc<dyn Any>,
    },
    /// The value of a computed value, which stays valid when it is computed again.
    Shared(Rc<T>),
}

/// A value held by reference, from [`State::read`](crate::State::read) or
/// [`Computed::read`](crate::Computed::read). Drop it before writing the state: a write while it is
/// held is a usage error.
pub struct ReadRef<T: 'static> {
    held: Held<T>,
}

impl<T: 'static> ReadRef<T> {
    /// Holds `value`, a borrow of something that `owner` keeps alive.
    ///
    /// # Safety
    ///
    /// `value` must borrow from the contents of `owner`, which must not move while it is held.
    pub(crate) unsafe fn borrowed(value: Ref<'_, T>, owner: Rc<dyn Any>) -> Self {
        // SAFETY: the guard keeps `owner` alive, and drops the borrow first.
        let value = unsafe { std::mem::transmute::<Ref<'_, T>, Ref<'static, T>>(value) };

        Self {
            held: Held::Borrowed {
                value,
                _owner: owner,
            },
        }
    }

    pub(crate) fn shared(value: Rc<T>) -> Self {
        Self {
            held: Held::Shared(value),
        }
    }
}

impl<T: 'static> Deref for ReadRef<T> {
    type Target = T;

    fn deref(&self) -> &T {
        match &self.held {
            Held::Borrowed { value, .. } => value,
            Held::Shared(value) => value,
        }
    }
}

impl<T: fmt::Display + 'static> fmt::Display for ReadRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: fmt::Debug + 'static> fmt::Debug for ReadRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

/// A value of a state held for changing, from [`State::write`](crate::State::write): what read the
/// state is told it changed when the guard is dropped, whether or not the value differs.
pub struct WriteRef<T: 'static> {
    // Declared first, so the borrow ends before the owner can go and before the change is told.
    value: Option<RefMut<'static, T>>,
    node: NodeId,
    handle: Handle,
    _owner: Rc<dyn Any>,
}

impl<T: 'static> WriteRef<T> {
    /// Holds `value`, a borrow of something that `owner` keeps alive, for the state at `node`.
    ///
    /// # Safety
    ///
    /// `value` must borrow from the contents of `owner`, which must not move while it is held.
    pub(crate) unsafe fn borrowed(
        value: RefMut<'_, T>,
        node: NodeId,
        handle: Handle,
        owner: Rc<dyn Any>,
    ) -> Self {
        // SAFETY: the guard keeps `owner` alive, and drops the borrow first.
        let value = unsafe { std::mem::transmute::<RefMut<'_, T>, RefMut<'static, T>>(value) };

        Self {
            value: Some(value),
            node,
            handle,
            _owner: owner,
        }
    }
}

impl<T: 'static> Deref for WriteRef<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.value.as_deref().expect("held until it is dropped")
    }
}

impl<T: 'static> DerefMut for WriteRef<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_deref_mut().expect("held until it is dropped")
    }
}

impl<T: fmt::Debug + 'static> fmt::Debug for WriteRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: 'static> Drop for WriteRef<T> {
    fn drop(&mut self) {
        // The borrow ends first: what runs on the change may read the value.
        self.value = None;

        // Do not announce changes if unwinding from a panic or if the state was disposed while held.
        if std::thread::panicking() || !arena::is_alive(self.handle) {
            return;
        }

        let node = self.node;

        try_with_runtime(|rt| rt.notify_changed(node));
    }
}
