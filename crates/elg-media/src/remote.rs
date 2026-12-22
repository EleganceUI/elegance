//! State of the UI thread that other threads set.
//!
//! A reactive state belongs to the thread that made it, and a handle to it cannot go to another.
//! A [`Remote`] is made on the UI thread and keeps the state there; what it gives other threads is
//! a [`RemoteSetter`], which posts a task to the UI thread that sets the state.

use elg_core::ui_tasks::post_ui_task;
use elg_reactive::{State, without_scope};
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// The states of the remotes of this thread, by number.
    static STATES: RefCell<HashMap<u64, Box<dyn Any>>> = RefCell::default();
}

/// A state of the UI thread that [`RemoteSetter`]s of other threads set.
pub struct Remote<T: Clone + PartialEq + Send + 'static> {
    id: u64,
    state: State<T>,
}

impl<T: Clone + PartialEq + Send + 'static> Remote<T> {
    /// Makes the state. Call it on the UI thread.
    pub fn new(value: T) -> Self {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let state = without_scope(|| State::new(value));

        STATES.with(|states| states.borrow_mut().insert(id, Box::new(state)));

        Self { id, state }
    }

    /// The value, which effects and computed values that read it depend on.
    pub fn get(&self) -> T {
        self.state.get()
    }

    /// The value, without depending on it.
    pub fn peek(&self) -> T {
        self.state.peek()
    }

    /// The state, for what is made of it: bindings and computed values.
    pub fn state(&self) -> State<T> {
        self.state
    }

    /// Sets the value, on the UI thread.
    pub fn set(&self, value: T) {
        self.state.set(value);
    }

    /// What sets the value from any thread.
    pub fn setter(&self) -> RemoteSetter<T> {
        RemoteSetter {
            id: self.id,
            _value: PhantomData,
        }
    }
}

impl<T: Clone + PartialEq + Send + 'static> Drop for Remote<T> {
    fn drop(&mut self) {
        // At the end of a thread what holds a remote may be dropped after the table of states is
        // gone, which is nothing to remove.
        let _ = STATES.try_with(|states| states.borrow_mut().remove(&self.id));

        self.state.dispose();
    }
}

/// What is called when a task is dropped without having run.
struct Unrun(Option<Box<dyn FnOnce() + Send>>);

impl Unrun {
    /// The task is running: it is not dropped unrun.
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for Unrun {
    fn drop(&mut self) {
        if let Some(unrun) = self.0.take() {
            unrun();
        }
    }
}

/// Sets the value of a [`Remote`] from any thread, by posting a task to the UI thread. A remote
/// that is gone is not set.
pub struct RemoteSetter<T> {
    id: u64,
    _value: PhantomData<fn(T)>,
}

impl<T> std::fmt::Debug for RemoteSetter<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteSetter")
            .field("id", &self.id)
            .finish()
    }
}

impl<T> Clone for RemoteSetter<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            _value: PhantomData,
        }
    }
}

impl<T: Clone + PartialEq + Send + 'static> RemoteSetter<T> {
    /// Sets the value to what `latest` says when the task runs, which is later than now: a number
    /// of these that are posted before any has run are one change, to the last of what was said. The
    /// task keeps nothing alive: if `latest` is gone when it runs, it does nothing.
    ///
    /// `unrun` is called if the task is dropped without running, as the tasks of a run that ended are,
    /// so that whoever waits for the task to say a change can post another.
    pub fn set_latest(
        &self,
        latest: std::sync::Weak<dyn Fn() -> T + Send + Sync>,
        unrun: impl FnOnce() + Send + 'static,
    ) {
        let id = self.id;
        let mut unrun = Unrun(Some(Box::new(unrun)));

        post_ui_task(move || {
            unrun.disarm();

            let Some(read) = latest.upgrade() else {
                return;
            };
            let value = read();

            let state = STATES.with(|states| {
                states
                    .borrow()
                    .get(&id)
                    .and_then(|state| state.downcast_ref::<State<T>>())
                    .copied()
            });

            if let Some(state) = state {
                state.set(value);
            }
        });
    }

    pub fn set(&self, value: T) {
        self.set_if(value, || true);
    }

    pub(crate) fn set_if(&self, value: T, still_valid: impl FnOnce() -> bool + Send + 'static) {
        let id = self.id;

        post_ui_task(move || {
            if !still_valid() {
                return;
            }

            let state = STATES.with(|states| {
                states
                    .borrow()
                    .get(&id)
                    .and_then(|state| state.downcast_ref::<State<T>>())
                    .copied()
            });

            if let Some(state) = state {
                state.set(value);
            }
        });
    }
}
