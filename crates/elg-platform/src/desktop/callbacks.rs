//! Callbacks of an app that a system answers to, from any thread.
//!
//! The callbacks of an app are not `Send`, and so they stay in a table of the UI thread. What a
//! backend is given is a closure that holds a number, and posts a task that finds the callback.

use crate::desktop::backend::Done;
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static PENDING: RefCell<HashMap<u64, Box<dyn Any>>> = RefCell::default();
}

/// What answers for a callback: called once, or dropped, which answers with the default.
struct Reply<T: Default + Send + 'static> {
    id: u64,
    spent: bool,
    _value: PhantomData<fn(T)>,
}

impl<T: Default + Send + 'static> Reply<T> {
    fn send(mut self, value: T) {
        self.spent = true;
        deliver(self.id, value);
    }
}

impl<T: Default + Send + 'static> Drop for Reply<T> {
    fn drop(&mut self) {
        // A backend that lost the dialog or the notification does not leave the app waiting.
        if !self.spent {
            deliver(self.id, T::default());
        }
    }
}

/// Runs the callback of `id` on the UI thread, if it is still there. A task of Elegance's is dropped
/// when the run it was posted in ends, and so an answer that comes late does not reach a later run.
fn deliver<T: Send + 'static>(id: u64, value: T) {
    elg_core::ui_tasks::post_ui_task(move || {
        let callback = PENDING.with(|pending| pending.borrow_mut().remove(&id));

        if let Some(callback) = callback
            && let Ok(callback) = callback.downcast::<Box<dyn FnOnce(T)>>()
        {
            (*callback)(value);
        }
    });
}

/// Keeps `callback` on the UI thread and gives the closure that answers it from any thread.
pub fn once<T: Default + Send + 'static>(callback: impl FnOnce(T) + 'static) -> Done<T> {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let callback: Box<dyn FnOnce(T)> = Box::new(callback);

    PENDING.with(|pending| pending.borrow_mut().insert(id, Box::new(callback)));

    let reply = Reply::<T> {
        id,
        spent: false,
        _value: PhantomData,
    };

    Box::new(move |value| reply.send(value))
}

/// The callbacks that are waiting go, without being called.
pub fn forget_all() {
    // Dropped outside the borrow: dropping a callback can drop what makes more.
    let all = PENDING.with(|pending| std::mem::take(&mut *pending.borrow_mut()));

    drop(all);
}
