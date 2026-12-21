//! The semaphore that signals the end of the work of one frame, exported as a descriptor for the
//! renderer to wait on. It is made for each frame: a binary semaphore that the renderer imported
//! and waited on is not one to signal again, while the memory of the image is used for many frames.

use super::context::Context;
use crate::Error;
use ash::vk;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;

pub(super) struct Signal {
    context: Arc<Context>,
    pub semaphore: vk::Semaphore,
    fd: OwnedFd,
}

impl Signal {
    /// A signal for one frame, or none where the device cannot export semaphores (the producer then
    /// waits on the CPU).
    pub fn new(context: &Arc<Context>) -> Result<Option<Self>, Error> {
        let Some(functions) = &context.semaphore_fd else {
            return Ok(None);
        };
        let mut export = vk::ExportSemaphoreCreateInfo::default()
            .handle_types(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut export);

        // SAFETY: the info lives until the call returns.
        let semaphore =
            unsafe { context.raw.create_semaphore(&info, None) }.map_err(Error::device)?;
        let get = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(semaphore)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);

        // SAFETY: the semaphore was made to be exported as a descriptor of this type.
        let fd = match unsafe { functions.get_semaphore_fd(&get) } {
            Ok(fd) => fd,
            Err(error) => {
                // SAFETY: nothing has used the semaphore.
                unsafe { context.raw.destroy_semaphore(semaphore, None) };

                return Err(Error::device(error));
            }
        };

        Ok(Some(Self {
            context: context.clone(),
            semaphore,
            // SAFETY: the descriptor is new, and is ours.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
        }))
    }

    pub fn fd(&self) -> i32 {
        self.fd.as_raw_fd()
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: the semaphore is this device's, and nothing of the GPU uses it any more, which is
        // what a frame waits for before it lets go of its signal (and leaks the frame when it cannot).
        unsafe { self.context.raw.destroy_semaphore(self.semaphore, None) };
    }
}
