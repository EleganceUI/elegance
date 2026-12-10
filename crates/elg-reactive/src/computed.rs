//! Computed values, bindings and signals.

use crate::State;
use crate::runtime::{Kind, NodeId, Outcome, try_with_runtime, with_runtime};
use elg_core::AppException;
use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;

struct Cell<T> {
    value: RefCell<Option<Rc<T>>>,
    error: RefCell<Option<Box<dyn Any + Send>>>,
}

struct ComputedInner<T> {
    id: NodeId,
    cell: Rc<Cell<T>>,
}

impl<T> Drop for ComputedInner<T> {
    fn drop(&mut self) {
        let id = self.id;
        try_with_runtime(|rt| rt.dispose(id));
    }
}

/// A value derived from other reactive values. It is computed when first read, kept until a
/// dependency changes, and recomputed on the next read after that.
///
/// A computed value that equals its previous value does not count as changed for what depends on
/// it (see [`Computed::new`]). If the function panics, the panic reaches the reader, and later
/// reads rethrow it without running the function again until a dependency changes. A borrow from
/// [`with`](Computed::with) is valid until the value next recomputes.
pub struct Computed<T: 'static> {
    inner: Rc<ComputedInner<T>>,
}

impl<T: 'static> Clone for Computed<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T: 'static> Computed<T> {
    fn build(function: impl Fn() -> T + 'static, same: fn(&T, &T) -> bool) -> Self {
        let cell = Rc::new(Cell {
            value: RefCell::new(None),
            error: RefCell::new(None),
        });
        let shared = cell.clone();
        let run = Box::new(move || match catch_unwind(AssertUnwindSafe(&function)) {
            Err(payload) => {
                *shared.error.borrow_mut() = Some(payload);
                Outcome::Threw
            }
            Ok(new) => {
                let recovered = shared.error.borrow_mut().take().is_some();
                let mut slot = shared.value.borrow_mut();
                if !recovered && slot.as_ref().is_some_and(|old| same(old, &new)) {
                    Outcome::Unchanged
                } else {
                    let old = slot.replace(Rc::new(new));
                    drop(slot);
                    drop(old);
                    Outcome::Changed
                }
            }
        });
        let id = with_runtime(|rt| rt.new_node(Kind::Computed, Some(run), None, false));
        Self {
            inner: Rc::new(ComputedInner { id, cell }),
        }
    }

    /// A computed value that counts as changed whenever it recomputes, even to an equal value.
    /// Use it for types that cannot be compared.
    pub fn new_always(function: impl Fn() -> T + 'static) -> Self {
        Self::build(function, |_, _| false)
    }

    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        if let Some(payload) = self.inner.cell.error.borrow().as_ref() {
            resume_unwind(AppException::duplicate_payload(payload.as_ref()));
        }
        // Holding an `Rc` rather than a borrow lets `f` write what this value depends on and read
        // it again: the recompute swaps the `Rc` and this one stays valid.
        let value = self.inner.cell.value.borrow().clone();
        f(&value.expect("a computed value that did not panic holds a value"))
    }

    /// Reads the value through `f`, depending on it. Rethrows what the function panicked with.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        with_runtime(|rt| rt.track(self.inner.id));
        self.read(f)
    }

    /// Reads the value through `f` without depending on it.
    pub fn peek_with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        with_runtime(|rt| rt.refresh(self.inner.id));
        self.read(f)
    }
}

impl<T: PartialEq + 'static> Computed<T> {
    /// A computed value of `function`. It counts as changed only when it recomputes to a value
    /// that differs from the previous one.
    pub fn new(function: impl Fn() -> T + 'static) -> Self {
        Self::build(function, |a, b| a == b)
    }
}

impl<T: Clone + 'static> Computed<T> {
    /// A copy of the value, depending on it.
    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    /// A copy of the value without depending on it.
    pub fn peek(&self) -> T {
        self.peek_with(T::clone)
    }
}

/// A read-write view of a value: a getter and a setter.
pub struct Binding<T: 'static> {
    getter: Rc<dyn Fn() -> T>,
    setter: Rc<dyn Fn(T)>,
}

impl<T: 'static> Clone for Binding<T> {
    fn clone(&self) -> Self {
        Self {
            getter: self.getter.clone(),
            setter: self.setter.clone(),
        }
    }
}

impl<T: 'static> Binding<T> {
    /// A binding made of a getter and a setter.
    pub fn new(getter: impl Fn() -> T + 'static, setter: impl Fn(T) + 'static) -> Self {
        Self {
            getter: Rc::new(getter),
            setter: Rc::new(setter),
        }
    }

    /// Reads through the getter.
    pub fn get(&self) -> T {
        (self.getter)()
    }

    /// Writes through the setter.
    pub fn set(&self, value: T) {
        (self.setter)(value);
    }

    /// Reads, changes and writes back. The three steps are not atomic.
    pub fn update(&self, f: impl FnOnce(T) -> T) {
        self.set(f(self.get()));
    }
}

impl<T: Clone + 'static> Binding<T> {
    /// A binding that always reads `value` and ignores writes.
    pub fn constant(value: T) -> Self {
        Self::new(move || value.clone(), |_| {})
    }
}

impl<T: Clone + PartialEq + 'static> State<T> {
    /// A binding that reads this state (depending on it) and writes it with [`State::set`].
    pub fn binding(&self) -> Binding<T> {
        let (read, write) = (self.clone(), self.clone());
        Binding::new(move || read.get(), move |value| write.set(value))
    }
}

/// A read-only view of a value, made from a state, binding, computed value or closure.
pub struct Signal<T: 'static> {
    getter: Rc<dyn Fn() -> T>,
}

impl<T: 'static> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Self {
            getter: self.getter.clone(),
        }
    }
}

impl<T: 'static> Signal<T> {
    /// A signal that calls `getter` on every read.
    pub fn new(getter: impl Fn() -> T + 'static) -> Self {
        Self {
            getter: Rc::new(getter),
        }
    }

    /// Reads the value.
    pub fn get(&self) -> T {
        (self.getter)()
    }
}

impl<T: Clone + 'static> Signal<T> {
    /// A signal that always reads `value`.
    pub fn constant(value: T) -> Self {
        Self::new(move || value.clone())
    }
}

impl<T: Clone + 'static> From<State<T>> for Signal<T> {
    fn from(state: State<T>) -> Self {
        Self::new(move || state.get())
    }
}

impl<T: Clone + 'static> From<Computed<T>> for Signal<T> {
    fn from(computed: Computed<T>) -> Self {
        Self::new(move || computed.get())
    }
}

impl<T: 'static> From<Binding<T>> for Signal<T> {
    fn from(binding: Binding<T>) -> Self {
        Self::new(move || binding.get())
    }
}

impl<T: std::fmt::Display + 'static> std::fmt::Display for Computed<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.with(|value| value.fmt(f))
    }
}

impl<T: std::fmt::Display + 'static> std::fmt::Display for Binding<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (self.getter)().fmt(f)
    }
}

impl<T: std::fmt::Display + 'static> std::fmt::Display for Signal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (self.getter)().fmt(f)
    }
}
