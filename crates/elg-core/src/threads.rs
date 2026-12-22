//! Threads with a chosen stack size, and per-thread setup hooks.

use crate::log_internal_error;
use std::io;
use std::sync::OnceLock;
use std::thread::{self, JoinHandle};

type Hook = fn();

static HOOKS: OnceLock<(Hook, Hook)> = OnceLock::new();

/// Installs functions that run when an Elegance thread starts and ends, for platform setup such
/// as joining a COM apartment. Only the first call has any effect.
pub fn set_thread_setup_hooks(begin: fn(), end: fn()) {
    let _ = HOOKS.set((begin, end));
}

/// Runs the platform setup for the current thread on creation and the teardown on drop.
/// `!Send` and `!Sync` because setup and teardown are thread-affine (e.g. COM apartment).
pub struct ThreadSetup(std::marker::PhantomData<*const ()>);

impl ThreadSetup {
    /// Runs the begin hook, if one is installed.
    pub fn new() -> Self {
        if let Some((begin, _)) = HOOKS.get() {
            begin();
        }
        Self(std::marker::PhantomData)
    }
}

impl Default for ThreadSetup {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ThreadSetup {
    fn drop(&mut self) {
        if let Some((_, end)) = HOOKS.get() {
            end();
        }
    }
}

/// A thread with an explicit stack size that must be joined.
///
/// Dropping one that was not joined is a bug in Elegance: it is logged and the thread is left
/// running detached.
pub struct StackThread {
    handle: Option<JoinHandle<()>>,
}

impl StackThread {
    /// Starts `body` on a new thread with a stack of `stack_size` bytes. The thread runs the
    /// platform setup hooks around `body`.
    pub fn spawn(stack_size: usize, body: impl FnOnce() + Send + 'static) -> io::Result<Self> {
        let handle = thread::Builder::new()
            .stack_size(stack_size)
            .spawn(move || {
                let _setup = ThreadSetup::new();
                body();
            })?;
        Ok(Self {
            handle: Some(handle),
        })
    }

    /// Waits for the thread to end. Returns the panic if its body panicked.
    pub fn join(mut self) -> thread::Result<()> {
        match self.handle.take() {
            Some(handle) => handle.join(),
            None => Ok(()),
        }
    }
}

impl Drop for StackThread {
    fn drop(&mut self) {
        if self.handle.is_some() && !thread::panicking() {
            log_internal_error("a StackThread was dropped without being joined");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[test]
    fn a_stack_thread_runs_its_body_on_another_thread_and_ends_when_joined() {
        let ran_on = Arc::new(std::sync::Mutex::new(None));
        let slot = ran_on.clone();
        let thread = StackThread::spawn(1 << 20, move || {
            *slot.lock().unwrap() = Some(thread::current().id())
        })
        .unwrap();
        thread.join().unwrap();
        let id = ran_on.lock().unwrap().unwrap();
        assert_ne!(id, thread::current().id());
    }

    #[test]
    fn a_stack_thread_has_the_stack_it_was_asked_for() {
        fn deep(depth: u32) -> u32 {
            let buffer = [depth as u8; 4096];
            if depth == 0 {
                u32::from(buffer[0])
            } else {
                deep(depth - 1) + u32::from(std::hint::black_box(buffer)[1])
            }
        }
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        // About 16 MiB of frames: far more than a default thread's stack.
        StackThread::spawn(64 << 20, move || {
            deep(4000);
            flag.store(true, Ordering::Relaxed);
        })
        .unwrap()
        .join()
        .unwrap();
        assert!(done.load(Ordering::Relaxed));
    }

    #[test]
    fn a_panicking_body_is_returned_by_join() {
        let thread = StackThread::spawn(1 << 20, || panic!("body failed")).unwrap();
        assert!(thread.join().is_err());
    }

    #[test]
    fn setup_hooks_surround_the_body() {
        static BEGUN: AtomicUsize = AtomicUsize::new(0);
        static ENDED: AtomicUsize = AtomicUsize::new(0);
        set_thread_setup_hooks(
            || {
                BEGUN.fetch_add(1, Ordering::Relaxed);
            },
            || {
                ENDED.fetch_add(1, Ordering::Relaxed);
            },
        );
        StackThread::spawn(1 << 20, || {}).unwrap().join().unwrap();
        assert!(BEGUN.load(Ordering::Relaxed) >= 1 && ENDED.load(Ordering::Relaxed) >= 1);
    }
}
