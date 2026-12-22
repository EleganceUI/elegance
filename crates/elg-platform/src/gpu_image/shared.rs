//! What the importers that wait for the whole GPU share (Metal and Direct3D 12): the importer of a
//! device that cannot import, and the thread that gives frames back.
//!
//! Their release is completion-based like the Vulkan one: nothing is submitted that could read the
//! frame after the GPU is found idle, so no fence is passed back and the producer may use the memory
//! at once.

use elg_render::display::{
    ExternalFrame, ExternalImporter, GpuImageError, ImportRequest, ReleaseStatus,
};
use std::sync::mpsc::{Sender, channel};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

/// Error scopes around HAL texture wrapping/viewing, popped in strict LIFO order.
pub(super) struct Scopes(Vec<wgpu::ErrorScopeGuard>);

impl Scopes {
    pub fn push(device: &wgpu::Device) -> Self {
        Self(vec![
            device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
            device.push_error_scope(wgpu::ErrorFilter::Validation),
            device.push_error_scope(wgpu::ErrorFilter::Internal),
        ])
    }

    pub fn finish(mut self) -> Result<(), GpuImageError> {
        let mut failed = false;

        while let Some(scope) = self.0.pop() {
            let mut future = std::pin::pin!(scope.pop());
            let mut context = Context::from_waker(Waker::noop());
            if !matches!(future.as_mut().poll(&mut context), Poll::Ready(None)) {
                failed = true;
            }
        }

        if failed {
            Err(GpuImageError::ImportFailed)
        } else {
            Ok(())
        }
    }
}

impl Drop for Scopes {
    fn drop(&mut self) {
        while self.0.pop().is_some() {}
    }
}

/// How long the GPU is waited for to be done with a frame: past it the release says that
/// synchronization failed.
const WAIT: Duration = Duration::from_secs(2);

/// The importer of a device that cannot import this payload.
pub(super) struct Refuses(pub GpuImageError);

impl ExternalImporter for Refuses {
    fn import(&self, _: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        Err(self.0)
    }
}

/// A frame's end: waits for the GPU and delivers the release.
pub(super) type Work = Box<dyn FnOnce() + Send>;

/// Starts the thread that runs the works, until the last sender is dropped: the thread that lets go
/// of the last reference to a frame must not wait for the GPU.
pub(super) fn spawn(name: &str) -> std::io::Result<Sender<Work>> {
    let (sender, receiver) = channel::<Work>();

    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            for work in receiver {
                // A work that fails badly is one frame's release, and not the thread's end: its
                // delivery says that synchronization failed as it drops.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            }
        })?;

    Ok(sender)
}

/// Waits for the GPU to finish what the device was given before, which includes every read of the
/// frames that were drawn.
pub(super) fn idle(device: &wgpu::Device, queue: &wgpu::Queue) -> ReleaseStatus {
    // An empty submission is behind everything submitted before it on the queue.
    let Some(index) = queue.submit(std::iter::empty()) else {
        return ReleaseStatus::SyncFailed;
    };
    let wait = wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: Some(WAIT),
    };

    match device.poll(wait) {
        Ok(_) => ReleaseStatus::Ok,
        Err(_) => ReleaseStatus::SyncFailed,
    }
}
