//! Shared wgpu error-scope guard that captures OutOfMemory, Validation, and Internal errors and
//! guarantees LIFO drop ordering on early returns.

use crate::Error;
use std::task::{Context, Poll, Waker};

/// Error scopes of the device around a HAL/submission operation, popped in reverse order both on
/// normal completion and when dropped early.
pub(super) struct Scopes(Vec<wgpu::ErrorScopeGuard>);

impl Scopes {
    pub fn push(device: &wgpu::Device) -> Self {
        Self(vec![
            device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
            device.push_error_scope(wgpu::ErrorFilter::Validation),
            device.push_error_scope(wgpu::ErrorFilter::Internal),
        ])
    }

    /// The first error, if there was one. A scope that is not finished counts as an error.
    pub fn finish(mut self) -> Result<(), Error> {
        let mut first = None;

        while let Some(scope) = self.0.pop() {
            let mut future = std::pin::pin!(scope.pop());
            let mut context = Context::from_waker(Waker::noop());
            let found = match future.as_mut().poll(&mut context) {
                Poll::Ready(None) => None,
                Poll::Ready(Some(error)) => Some(error.to_string()),
                Poll::Pending => Some("an error scope of the device is not finished".into()),
            };

            first = first.or(found);
        }

        first.map_or(Ok(()), |error| Err(Error::Device(error)))
    }
}

impl Drop for Scopes {
    fn drop(&mut self) {
        // wgpu requires error scopes to be popped in strict LIFO order; Vec::drop drops from index 0
        // forward, which would panic on early error returns before `finish()`.
        while self.0.pop().is_some() {}
    }
}
