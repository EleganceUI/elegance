//! Scopes own effects, timers and cleanup actions.

use crate::runtime::{NodeId, try_with_runtime, with_runtime};
use elg_core::log_error;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

pub(crate) struct ScopeInner {
    pub(crate) nodes: RefCell<Vec<NodeId>>,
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
pub struct ScopeGuard {
    previous: Option<Rc<ScopeInner>>,
}

impl Scope {
    /// An empty scope.
    pub fn new() -> Self {
        Self {
            inner: Rc::new(ScopeInner {
                nodes: RefCell::new(Vec::new()),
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
        try_with_runtime(|rt| *rt.scope.borrow_mut() = previous);
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        let nodes = std::mem::take(&mut *self.inner.nodes.borrow_mut());
        for node in nodes {
            try_with_runtime(|rt| rt.dispose(node));
        }
        let cleanups = std::mem::take(&mut *self.inner.cleanups.borrow_mut());
        for cleanup in cleanups.into_iter().rev() {
            if catch_unwind(AssertUnwindSafe(cleanup)).is_err() {
                log_error("a cleanup action panicked while its scope ended");
            }
        }
    }
}

impl ScopeInner {
    pub(crate) fn add_cleanup(&self, cleanup: Box<dyn FnOnce()>) {
        self.cleanups.borrow_mut().push(cleanup);
    }
}

pub(crate) fn current_scope() -> Option<Rc<ScopeInner>> {
    with_runtime(|rt| rt.scope.borrow().clone())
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
