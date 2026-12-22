//! Computed values, bindings and signals.

use crate::State;
use crate::arena::{self, Handle};
use crate::runtime::{Kind, NodeId, Outcome, try_with_runtime, with_runtime};
use elg_core::AppException;
use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;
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
///
/// Like a state it is `Copy`, lives as long as the scope that was current when it was made, and
/// is not `Send`.
pub struct Computed<T: 'static> {
    handle: Handle,
    _marker: PhantomData<*const T>,
}

impl<T: 'static> Clone for Computed<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Computed<T> {}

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
                let had_error = shared.error.borrow().is_some();
                let old_clone = shared.value.borrow().clone();
                let is_same = if had_error {
                    Ok(false)
                } else if let Some(old) = old_clone.as_ref() {
                    catch_unwind(AssertUnwindSafe(|| same(old, &new)))
                } else {
                    Ok(false)
                };

                match is_same {
                    Err(payload) => {
                        *shared.error.borrow_mut() = Some(payload);
                        Outcome::Threw
                    }
                    Ok(true) => {
                        let _ = shared.error.borrow_mut().take();
                        Outcome::Unchanged
                    }
                    Ok(false) => {
                        let _ = shared.error.borrow_mut().take();
                        let old = shared.value.borrow_mut().replace(Rc::new(new));
                        drop(old);
                        Outcome::Changed
                    }
                }
            }
        });
        let id = with_runtime(|rt| rt.new_node(Kind::Computed, Some(run), None, false));

        Self {
            handle: arena::alloc(Rc::new(ComputedInner { id, cell })),
            _marker: PhantomData,
        }
    }

    #[track_caller]
    fn inner(&self) -> Rc<ComputedInner<T>> {
        arena::get(self.handle)
    }

    /// Ends this computed value ahead of its scope (or frees one made with [`without_scope`](crate::without_scope)).
    pub fn dispose(self) {
        arena::free(self.handle);
    }

    /// Whether this computed value has not been disposed of.
    pub fn is_alive(&self) -> bool {
        arena::try_get::<ComputedInner<T>>(self.handle).is_some()
    }

    /// A computed value that counts as changed whenever it recomputes, even to an equal value.
    /// Use it for types that cannot be compared.
    pub fn new_always(function: impl Fn() -> T + 'static) -> Self {
        Self::build(function, |_, _| false)
    }

    fn read_with<R>(inner: &ComputedInner<T>, f: impl FnOnce(&T) -> R) -> R {
        if let Some(payload) = inner.cell.error.borrow().as_ref() {
            resume_unwind(AppException::duplicate_payload(payload.as_ref()));
        }
        // Holding an `Rc` rather than a borrow lets `f` write what this value depends on and read
        // it again: the recompute swaps the `Rc` and this one stays valid.
        let value = inner.cell.value.borrow().clone();
        f(&value.expect("a computed value that did not panic holds a value"))
    }

    /// Reads the value through `f`, depending on it. Rethrows what the function panicked with.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let inner = self.inner();

        with_runtime(|rt| rt.track(inner.id));

        Self::read_with(&inner, f)
    }

    /// Reads the value through `f` without depending on it.
    pub fn peek_with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let inner = self.inner();

        with_runtime(|rt| rt.refresh(inner.id));

        Self::read_with(&inner, f)
    }

    /// The value held by reference, depending on it. Rethrows what the function panicked with. The
    /// guard stays valid when the value is computed again.
    pub fn read(&self) -> crate::guards::ReadRef<T> {
        let inner = self.inner();

        with_runtime(|rt| rt.track(inner.id));

        Self::read_shared(&inner)
    }

    fn read_shared(inner: &ComputedInner<T>) -> crate::guards::ReadRef<T> {
        if let Some(payload) = inner.cell.error.borrow().as_ref() {
            resume_unwind(AppException::duplicate_payload(payload.as_ref()));
        }

        let value = inner.cell.value.borrow().clone();

        crate::guards::ReadRef::shared(
            value.expect("a computed value that did not panic holds a value"),
        )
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

struct BindingInner<T> {
    getter: Box<dyn Fn() -> T>,
    setter: Box<dyn Fn(T)>,
}

/// A read-write view of a value: a getter and a setter. It is `Copy`, with the lifetime of the
/// scope that was current when it was made.
pub struct Binding<T: 'static> {
    handle: Handle,
    _marker: PhantomData<*const T>,
}

impl<T: 'static> Clone for Binding<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Binding<T> {}

impl<T: 'static> Binding<T> {
    /// A binding made of a getter and a setter.
    pub fn new(getter: impl Fn() -> T + 'static, setter: impl Fn(T) + 'static) -> Self {
        let inner = BindingInner {
            getter: Box::new(getter),
            setter: Box::new(setter),
        };

        Self {
            handle: arena::alloc(Rc::new(inner)),
            _marker: PhantomData,
        }
    }

    #[track_caller]
    fn inner(&self) -> Rc<BindingInner<T>> {
        arena::get(self.handle)
    }

    /// Reads through the getter.
    pub fn get(&self) -> T {
        (self.inner().getter)()
    }

    /// Writes through the setter. Does nothing once the scope that made the binding has ended.
    pub fn set(&self, value: T) {
        if let Some(inner) = arena::try_get::<BindingInner<T>>(self.handle) {
            (inner.setter)(value);
        }
    }

    /// Ends this binding ahead of its scope (or frees one made with [`without_scope`](crate::without_scope)).
    pub fn dispose(self) {
        arena::free(self.handle);
    }

    /// Whether this binding has not been disposed of.
    pub fn is_alive(&self) -> bool {
        arena::try_get::<BindingInner<T>>(self.handle).is_some()
    }

    /// A binding that reads through `getter` and ignores writes.
    pub fn read_only(getter: impl Fn() -> T + 'static) -> Self {
        Self::new(getter, |_| {})
    }
}

impl<T: Clone + 'static> Binding<T> {
    /// Reads, changes in place and writes back: `binding.update(|value| value.push(1))`. The three
    /// steps are not atomic.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let mut value = self.get();

        f(&mut value);
        self.set(value);
    }

    /// A binding that always reads `value` and ignores writes.
    pub fn constant(value: T) -> Self {
        Self::new(move || value.clone(), |_| {})
    }
}

impl<T: Clone + PartialEq + 'static> State<T> {
    /// A binding that reads this state (depending on it) and writes it with [`State::set`].
    pub fn binding(&self) -> Binding<T> {
        let (read, write) = (*self, *self);
        Binding::new(move || read.get(), move |value| write.set(value))
    }
}

/// `Binding::from(state)`, as [`State::binding`].
impl<T: Clone + PartialEq + 'static> From<State<T>> for Binding<T> {
    fn from(state: State<T>) -> Self {
        state.binding()
    }
}

/// `count += 1` through a binding, as for a state.
impl<T: std::ops::AddAssign<U> + Clone + 'static, U> std::ops::AddAssign<U> for Binding<T> {
    fn add_assign(&mut self, amount: U) {
        self.update(|value| *value += amount);
    }
}

/// `count -= 1` through a binding.
impl<T: std::ops::SubAssign<U> + Clone + 'static, U> std::ops::SubAssign<U> for Binding<T> {
    fn sub_assign(&mut self, amount: U) {
        self.update(|value| *value -= amount);
    }
}

struct SignalInner<T> {
    getter: Box<dyn Fn() -> T>,
}

/// A read-only view of a value, made from a state, binding, computed value or closure. It is
/// `Copy`, with the lifetime of the scope that was current when it was made.
pub struct Signal<T: 'static> {
    handle: Handle,
    _marker: PhantomData<*const T>,
}

impl<T: 'static> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Signal<T> {}

impl<T: 'static> Signal<T> {
    /// A signal that calls `getter` on every read.
    pub fn new(getter: impl Fn() -> T + 'static) -> Self {
        let inner = SignalInner {
            getter: Box::new(getter),
        };

        Self {
            handle: arena::alloc(Rc::new(inner)),
            _marker: PhantomData,
        }
    }

    /// Ends this signal ahead of its scope (or frees one made with [`without_scope`](crate::without_scope)).
    pub fn dispose(self) {
        arena::free(self.handle);
    }

    /// Whether this signal has not been disposed of.
    pub fn is_alive(&self) -> bool {
        arena::try_get::<SignalInner<T>>(self.handle).is_some()
    }

    /// Reads the value.
    pub fn get(&self) -> T {
        let inner: Rc<SignalInner<T>> = arena::get(self.handle);

        (inner.getter)()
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
        self.get().fmt(f)
    }
}

impl<T: std::fmt::Display + 'static> std::fmt::Display for Signal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.get().fmt(f)
    }
}
