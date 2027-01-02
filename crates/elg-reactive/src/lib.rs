//! Fine-grained reactivity: states, computed values and effects.
//!
//! The runtime belongs to one thread. Handles are not `Send`, so using reactive state from the
//! wrong thread is a compile error rather than a runtime one.

mod arena;
mod computed;
mod guards;
mod kept;
mod runtime;
mod scope;
mod state;
mod timers;

use runtime::{try_with_runtime, with_runtime};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;

pub use arena::live_handles;
pub use computed::{Binding, Computed, Signal};
pub use guards::{ReadRef, WriteRef};
pub use kept::KeptStates;
pub use runtime::Transaction;
pub use scope::{
    Scope, ScopeGuard, ScopeRef, current_scope_ref, has_scope, on_scope_end, without_scope,
};
pub use state::State;
pub use timers::{
    Timer, after, cancel_all_timers, clear_lifecycle_actions, every, has_lifecycle_actions,
    next_timer_due, queue_lifecycle_action, run_due_timers, run_lifecycle_actions,
};

use elg_core::{AppCode, run_app_code, throw_usage};
use runtime::{Kind, Outcome};
use std::rc::Weak;

/// A value computed from other state, kept until what it read changes: `let doubled = computed(move ||
/// count.get() * 2);`
pub fn computed<T: PartialEq + 'static>(function: impl Fn() -> T + 'static) -> Computed<T> {
    Computed::new(function)
}

/// Starts an effect owned by the current scope: it runs now, and again after a flush whenever
/// something it read changed. Panics with a usage error when no scope is current.
pub fn effect(f: impl FnMut() + 'static) {
    start_effect(f, false);
}

/// Like [`effect`]. A priority effect runs before the other scheduled effects in a flush.
pub fn start_effect(mut f: impl FnMut() + 'static, priority: bool) {
    let Some(scope) = scope::current_scope() else {
        throw_usage(
            "effect() must be called while building views, so it has an owner that ends it",
        );
    };
    let owner: Weak<_> = Rc::downgrade(&scope);
    let run = Box::new(move || {
        f();
        Outcome::Unchanged
    });
    let id = with_runtime(|rt| rt.new_node(Kind::Effect, Some(run), Some(owner), priority));
    scope.nodes.borrow_mut().push(id);
    run_app_code(AppCode::Effect, || {
        with_runtime(|rt| {
            rt.update(id);
        });
    });
}

/// A place to read state in, on demand: what [`Tracker::track`] reads is what the tracker depends
/// on, and once any of it changes, the tracker tells that, once, and depends on nothing until it is
/// asked to track again.
pub struct Tracker {
    id: runtime::NodeId,
}

/// Starts a tracker owned by the current scope, which calls `changed` after something it read
/// changed. Panics with a usage error when no scope is current.
pub fn tracker(mut changed: impl FnMut() + 'static) -> Tracker {
    let Some(scope) = scope::current_scope() else {
        throw_usage(
            "tracker() must be called while building views, so it has an owner that ends it",
        );
    };
    let owner: Weak<_> = Rc::downgrade(&scope);
    let mut started = false;
    let run = Box::new(move || {
        // The first run is the start; after it, what runs is a change of what was read.
        // Run `changed` untracked so reactive reads inside it do not re-subscribe the tracker.
        if std::mem::replace(&mut started, true) {
            untrack(&mut changed);
        }

        Outcome::Unchanged
    });
    let id = with_runtime(|rt| rt.new_node(Kind::Effect, Some(run), Some(owner), false));

    scope.nodes.borrow_mut().push(id);
    with_runtime(|rt| rt.update(id));

    Tracker { id }
}

impl Tracker {
    /// Whether the scope that owns it is still there. Once it has ended, so has what else was made in it.
    pub fn is_alive(&self) -> bool {
        with_runtime(|rt| rt.contains(self.id))
    }

    /// Runs `f` and returns what it returns, and depends on what it reads, instead of on what it
    /// read the last time.
    pub fn track<R>(&self, f: impl FnOnce() -> R) -> R {
        with_runtime(|rt| rt.run_reading(self.id, f))
    }

    /// Runs `f` and returns what it returns, and depends on what it reads as well as on what it read before: for what
    /// is worked out in several steps that are all kept.
    pub fn track_also<R>(&self, f: impl FnOnce() -> R) -> R {
        with_runtime(|rt| rt.run_reading_also(self.id, f))
    }
}

/// Whether what is read now is tracked: an effect, a computed value or a [`Tracker`] is running, and this is not in
/// [`untrack`].
pub fn is_tracking() -> bool {
    with_runtime(|rt| rt.is_tracking())
}

/// Runs `f` without making the running effect or computed value depend on what `f` reads.
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            try_with_runtime(|rt| rt.end_untracked());
        }
    }
    with_runtime(|rt| rt.begin_untracked());
    let _restore = Restore;
    f()
}

/// Runs `f` at once and holds back the effects it schedules until the outermost batch ends,
/// then flushes if that is allowed. If `f` panics the effects stay scheduled.
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    with_runtime(|rt| rt.begin_batch());
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => {
            with_runtime(|rt| rt.end_batch(true));
            value
        }
        Err(payload) => {
            with_runtime(|rt| rt.end_batch(false));
            resume_unwind(payload)
        }
    }
}

/// Holds back flushes while it lives, like a batch that never flushes when it ends. The event
/// dispatcher, layout and paint hold one.
pub struct DeferEffects(());

impl DeferEffects {
    /// Starts deferring flushes.
    pub fn new() -> Self {
        with_runtime(|rt| rt.begin_batch());
        Self(())
    }
}

impl Default for DeferEffects {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DeferEffects {
    fn drop(&mut self) {
        try_with_runtime(|rt| rt.end_batch(false));
    }
}

/// Runs the scheduled effects now, unless a batch, a running effect or computed value, or
/// another flush forbids it, in which case they stay scheduled.
pub fn flush_effects() {
    elg_core::elg_zone!("flush effects");

    with_runtime(|rt| rt.flush_effects());
}

/// Whether any effect is scheduled to run.
pub fn has_scheduled_effects() -> bool {
    with_runtime(|rt| rt.has_scheduled_effects())
}

/// Installs a function called when the first effect is scheduled while none was. It only wakes
/// the event loop and must not call back into Elegance.
pub fn set_effects_waker(waker: Option<Rc<dyn Fn()>>) {
    with_runtime(|rt| rt.set_waker(waker));
}

/// Starts a transaction: effects scheduled by writes made until [`end_transaction`] carry
/// `transaction` and run with it as [`current_transaction`]. Returns the transaction that was
/// active, to hand back to `end_transaction`.
pub fn begin_transaction(transaction: Option<Transaction>) -> Option<Transaction> {
    with_runtime(|rt| rt.begin_transaction(transaction))
}

/// Ends a transaction, restoring the one [`begin_transaction`] returned.
pub fn end_transaction(previous: Option<Transaction>) {
    with_runtime(|rt| rt.end_transaction(previous));
}

/// The transaction of the effect that is running, if it was scheduled inside one.
pub fn current_transaction() -> Option<Transaction> {
    with_runtime(|rt| rt.current_animation())
}

/// The transaction that a write made now is in: that of the open [`begin_transaction`], if any.
pub fn open_transaction() -> Option<Transaction> {
    with_runtime(|rt| rt.open_transaction())
}

/// The latest transaction an effect ran with since the last call, and forgets it.
pub fn take_flush_transaction() -> Option<Transaction> {
    with_runtime(|rt| rt.take_flush_animation())
}

/// The number of the current update: one frame's flushes share it, and [`end_update`] ends it.
pub fn current_update() -> u64 {
    with_runtime(|rt| rt.current_update())
}

/// Ends the current update, after a frame's layout.
pub fn end_update() {
    with_runtime(|rt| rt.end_update());
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod timer_tests;
