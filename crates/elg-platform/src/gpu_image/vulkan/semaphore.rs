//! The semaphore of a producer, which the writes of the producer signal, imported to be waited on
//! by the submission that takes the image.
//!
//! A semaphore of an opaque file descriptor is shared by reference: the wait of this device
//! consumes the signal that the producer made, so each frame has a semaphore of its own.

use super::{Gpu, Hal};
use ash::vk;
use elg_render::display::GpuImageError;
use std::os::fd::{BorrowedFd, IntoRawFd};

/// A binary semaphore of this device that the producer's signal is imported into. It is destroyed by
/// [`destroy`](Self::destroy), once the submission that waits for it has finished, and by nothing
/// else: a semaphore that a pending submission refers to is never destroyed, and is left instead.
pub(super) struct ProducerWait {
    semaphore: vk::Semaphore,
}

impl ProducerWait {
    /// Imports the semaphore of `fd`, which the producer keeps: the driver is given a copy.
    pub(super) fn import(gpu: &Gpu, fd: i32) -> Result<Self, GpuImageError> {
        let Some(functions) = &gpu.semaphore_fd else {
            return Err(GpuImageError::Unsupported);
        };

        // SAFETY: the semaphore is made on this device, for nothing else to see.
        let semaphore = unsafe {
            gpu.raw
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
        }
        .map_err(|_| GpuImageError::ImportFailed)?;

        // SAFETY: the payload was validated, so the descriptor is not negative; the producer keeps
        // it open while the frame is handed over.
        let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };

        let Ok(copy) = borrowed.try_clone_to_owned() else {
            // SAFETY: made above, and used by nothing.
            unsafe { gpu.raw.destroy_semaphore(semaphore, None) };

            return Err(GpuImageError::ImportFailed);
        };

        let info = vk::ImportSemaphoreFdInfoKHR::default()
            .semaphore(semaphore)
            .flags(vk::SemaphoreImportFlags::TEMPORARY)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD)
            .fd(std::os::fd::AsRawFd::as_raw_fd(&copy));

        // SAFETY: the info is of the semaphore made here and of a descriptor that is a copy.
        match unsafe { functions.import_semaphore_fd(&info) } {
            Ok(()) => {
                // The driver owns the descriptor now.
                let _ = copy.into_raw_fd();

                Ok(Self { semaphore })
            }
            Err(_) => {
                drop(copy);

                // SAFETY: made above, and used by nothing.
                unsafe { gpu.raw.destroy_semaphore(semaphore, None) };

                Err(GpuImageError::ImportFailed)
            }
        }
    }

    pub(super) fn raw(&self) -> vk::Semaphore {
        self.semaphore
    }

    /// Takes the wait back from the next submission, if it is still waiting to be submitted, and
    /// destroys the semaphore when it is. When a submission may have taken it, it is left.
    pub(super) fn withdraw(self, gpu: &Gpu) {
        // SAFETY: the queue is only read, while the guard is held.
        let Some(queue) = (unsafe { gpu.queue.as_hal::<Hal>() }) else {
            return;
        };

        if queue.remove_wait_semaphore(self.semaphore) {
            // SAFETY: no submission refers to it: it was never staged, or is taken out again.
            unsafe { gpu.raw.destroy_semaphore(self.semaphore, None) };
        }
    }

    /// Destroys the semaphore.
    ///
    /// # Safety
    ///
    /// The submission that waited for it has finished.
    pub(super) unsafe fn destroy(self, gpu: &Gpu) {
        // SAFETY: as the caller says.
        unsafe { gpu.raw.destroy_semaphore(self.semaphore, None) };
    }
}
