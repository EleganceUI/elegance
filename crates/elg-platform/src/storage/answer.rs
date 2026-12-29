//! An answer that comes later, from whatever thread has it.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

/// What a storage that can take its time answers with: a future of a `T`.
///
/// What was asked for has begun before this is awaited, in the order of the calls, and goes on when this is dropped.
/// Await it in a future of the UI thread, such as one of `TaskContext::spawn_future`, or with the executor that another
/// thread has.
#[must_use = "the answer says whether it worked: await it"]
pub struct Answer<T> {
    state: Arc<Mutex<State<T>>>,
}

/// The other end of an [`Answer`]: it is sent once, on any thread.
pub struct Reply<T> {
    /// Hands the answer over, once.
    put: Option<Box<dyn FnOnce(T) + Send>>,
    /// What is answered as this is dropped: what was sent, or an error where nothing was, as when the work for it
    /// panics, so that nobody waits for ever.
    value: Option<T>,
}

struct State<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

/// An answer that is not there yet, and what sends it. `lost` is the answer where the reply is dropped unsent.
pub fn answer<T: Send + 'static>(lost: T) -> (Reply<T>, Answer<T>) {
    answer_by(lost, |value| value)
}

/// As [`answer`], where `finish` makes the answer of what is sent, on the thread that sends it.
pub fn answer_by<T: 'static, A: Send + 'static>(
    lost: T,
    finish: impl FnOnce(T) -> A + Send + 'static,
) -> (Reply<T>, Answer<A>) {
    let state = Arc::new(Mutex::new(State {
        value: None,
        waker: None,
    }));
    let sent = state.clone();
    let reply = Reply {
        put: Some(Box::new(move |value| put(&sent, finish(value)))),
        value: Some(lost),
    };

    (reply, Answer { state })
}

impl<T> Reply<T> {
    pub fn send(mut self, value: T) {
        self.value = Some(value);
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        if let (Some(put), Some(value)) = (self.put.take(), self.value.take()) {
            put(value);
        }
    }
}

fn put<T>(state: &Mutex<State<T>>, value: T) {
    let waker = {
        let mut state = lock(state);

        state.value = Some(value);
        state.waker.take()
    };

    // Outside the lock: a waker can poll the answer at once.
    if let Some(waker) = waker {
        waker.wake();
    }
}

impl<T> Future for Answer<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let mut state = lock(&self.state);

        match state.value.take() {
            Some(value) => Poll::Ready(value),
            None => {
                state.waker = Some(context.waker().clone());

                Poll::Pending
            }
        }
    }
}

fn lock<T>(state: &Mutex<State<T>>) -> MutexGuard<'_, State<T>> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Waits for `answer` on this thread.
#[cfg(test)]
pub(crate) fn wait_for<T>(answer: impl Future<Output = T>) -> T {
    struct Unpark(std::thread::Thread);

    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut answer = std::pin::pin!(answer);

    loop {
        match answer.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::park(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn an_answer_is_what_another_thread_sends_before_and_after_it_is_awaited() {
        for delay in [0, 20] {
            let (reply, answer) = answer("lost");
            let sender = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(delay));
                reply.send("sent");
            });

            if delay == 0 {
                std::thread::sleep(Duration::from_millis(20));
            }

            assert_eq!(wait_for(answer), "sent");
            sender.join().unwrap();
        }
    }

    #[test]
    fn a_reply_that_is_dropped_answers_what_it_was_made_with() {
        let (reply, answer) = answer("lost");

        std::thread::spawn(move || drop(reply)).join().unwrap();

        assert_eq!(wait_for(answer), "lost");
    }
}
