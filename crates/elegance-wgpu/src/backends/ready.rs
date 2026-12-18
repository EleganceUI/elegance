//! Finishes what wgpu makes ready at once on a desktop, without an executor.

use crate::Error;
use std::future::Future;
use std::task::{Context, Poll, Waker};

/// The value of a future that is finished the first time it is asked, such as the request of a
/// device on a desktop. One that is not is an error: the bridge never waits for an executor.
pub(super) fn ready<T>(future: impl Future<Output = T>) -> Result<T, Error> {
    let mut future = std::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());

    match future.as_mut().poll(&mut context) {
        Poll::Ready(value) => Ok(value),
        Poll::Pending => Err(Error::Device(
            "the graphics API did not answer at once".into(),
        )),
    }
}
