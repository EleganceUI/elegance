//! Scopes own effects, timers and cleanup actions.

use crate::arena::{self, Handle};
use crate::runtime::{NodeId, try_with_runtime, with_runtime};
use crate::timers::TimerStop;
use elg_core::log_error;
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

pub(crate) struct ScopeInner {
    ended: Cell<bool>,
    pub(crate) nodes: RefCell<Vec<NodeId>>,
    /// What made with this scope current, in the arena, which ends with it.
    handles: RefCell<Vec<Handle>>,
    timer_stops: RefCell<Vec<TimerStop>>,
    cleanups: RefCell<Vec<Box<dyn FnOnce()>>>,
}

/// The owner of effects, timers and cleanup actions.
///
/// Each mounted view has one. Dropping a scope disposes its effects, stops its timers, and then
/// runs its cleanup actions in the reverse of the order they were added.
pub struct Scope {
    inner: Rc<ScopeInner>,
}

/// Makes a scope current until dropped. See [`Scope::enter`].
/// A reference to a scope that does not keep it alive: to run work in the scope later, while it
/// is still there. What is made in it, timers and effects, ends with the scope.
#[derive(Clone)]
pub struct ScopeRef {
    inner: std::rc::Weak<ScopeInner>,
}

impl ScopeRef {
    /// Runs `f` with the scope current, if it is still there; none when it has ended.
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        let inner = self.inner.upgrade().filter(|s| !s.is_ended())?;
        let _guard = ScopeGuard {
            previous: with_runtime(|rt| rt.scope.replace(Some(inner))),
        };

        Some(f())
    }
}

/// The scope that is current, if there is one.
pub fn current_scope_ref() -> Option<ScopeRef> {
    current_scope().map(|inner| ScopeRef {
        inner: Rc::downgrade(&inner),
    })
}

pub struct ScopeGuard {
    previous: Option<Rc<ScopeInner>>,
}

impl Scope {
    /// An empty scope.
    pub fn new() -> Self {
        Self {
            inner: Rc::new(ScopeInner {
                ended: Cell::new(false),
                nodes: RefCell::new(Vec::new()),
                handles: RefCell::new(Vec::new()),
                timer_stops: RefCell::new(Vec::new()),
                cleanups: RefCell::new(Vec::new()),
            }),
        }
    }

    /// Makes this the current scope: effects and timers created while the guard lives belong to it.
    pub fn enter(&self) -> ScopeGuard {
        ScopeGuard {
            previous: with_runtime(|rt| rt.scope.replace(Some(self.inner.clone()))),
        }
    }

    /// Runs `f` with this scope current.
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.enter();
        f()
    }

    /// Adds an action to run when the scope ends, before the actions added earlier.
    pub fn on_end(&self, cleanup: impl FnOnce() + 'static) {
        self.inner.cleanups.borrow_mut().push(Box::new(cleanup));
    }
}

impl Default for Scope {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        try_with_runtime(|rt| {
            let _old = rt.scope.replace(previous);
        });
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        self.inner.ended.set(true);
        let nodes = std::mem::take(&mut *self.inner.nodes.borrow_mut());
        for node in nodes {
            try_with_runtime(|rt| rt.dispose(node));
        }
        // Timers stop before any cleanup action runs, so a cleanup sees them stopped.
        let stops = std::mem::take(&mut *self.inner.timer_stops.borrow_mut());
        for stop in stops {
            stop.stop();
        }
        let cleanups = std::mem::take(&mut *self.inner.cleanups.borrow_mut());
        for cleanup in cleanups.into_iter().rev() {
            if catch_unwind(AssertUnwindSafe(cleanup)).is_err() {
                log_error("a cleanup action panicked while its scope ended");
            }
        }
        // What the scope made ends last, so that a cleanup can still read it.
        let handles = std::mem::take(&mut *self.inner.handles.borrow_mut());
        for handle in handles.into_iter().rev() {
            arena::free(handle);
        }
    }
}

impl ScopeInner {
    pub(crate) fn is_ended(&self) -> bool {
        self.ended.get()
    }

    pub(crate) fn add_timer_stop(&self, stop: TimerStop) {
        let mut stops = self.timer_stops.borrow_mut();
        if stops.len() == stops.capacity() {
            stops.retain(|s| !s.is_dead());
        }
        stops.push(stop);
    }
}

pub(crate) fn current_scope() -> Option<Rc<ScopeInner>> {
    with_runtime(|rt| {
        rt.scope
            .borrow()
            .as_ref()
            .filter(|s| !s.is_ended())
            .cloned()
    })
}

/// Registers `cleanup` with the current scope, if there is one. Returns whether there was.
pub fn on_scope_end(cleanup: impl FnOnce() + 'static) -> bool {
    match current_scope() {
        Some(scope) => {
            scope.cleanups.borrow_mut().push(Box::new(cleanup));
            true
        }
        None => false,
    }
}

/// Whether a scope is current.
pub fn has_scope() -> bool {
    current_scope().is_some()
}

/// Runs `f` with no scope current: what it makes with [`State::new`](crate::State::new) and the
/// like belongs to no view, and lasts until it is disposed of or the thread ends. For what is
/// shared by views that come and go, such as an image that is kept for as long as one shows it.
///
/// It is not kept by a body that runs again either (see [`KeptStates`](crate::KeptStates)): each run makes it anew.
pub fn without_scope<R>(f: impl FnOnce() -> R) -> R {
    let previous = with_runtime(|rt| rt.scope.replace(None));
    let _restore = ScopeGuard { previous };

    crate::kept::without_kept(f)
}

/// Gives the current scope, if there is one, the handle, which ends with the scope.
pub(crate) fn own_handle(handle: Handle) {
    if let Some(scope) = current_scope() {
        scope.handles.borrow_mut().push(handle);
    }
}
