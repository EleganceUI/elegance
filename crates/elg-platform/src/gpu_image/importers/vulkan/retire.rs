//! Gives an image back to its producer, on a thread of its own: the thread that lets go of the last
//! reference to a frame must not wait for the GPU.
//!
//! The release is completion-based. The barrier is submitted and the GPU is waited for before the
//! producer hears of it, so no semaphore is passed back and the producer may use the memory at once.
//! That is stricter than the contract asks, and it works where the driver cannot export a semaphore.

use super::semaphore::ProducerWait;
use super::{Gpu, barrier};
use crate::gpu_image::VulkanRelease;
use ash::vk;
use elg_render::display::{ReleaseDelivery, ReleaseStatus};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

/// How long the GPU is waited for to finish a barrier: past it the release says that
/// synchronization failed.
const WAIT: Duration = Duration::from_secs(2);

/// A frame that is not shown any more.
pub(super) struct Job {
    pub gpu: Arc<Gpu>,
    /// Kept so that the image is not destroyed before it is given back.
    pub texture: wgpu::Texture,
    pub image: vk::Image,
    /// The layout the producer is given the image back in.
    pub layout: vk::ImageLayout,
    /// The semaphore of the producer that the frame waited for, to be destroyed once the work that
    /// waited for it is known to be finished.
    pub wait: Option<ProducerWait>,
    pub release: ReleaseDelivery,
}

/// Starts the thread that runs jobs, until the last sender of it is dropped.
pub(super) fn spawn() -> std::io::Result<Sender<Job>> {
    let (sender, receiver) = channel::<Job>();

    std::thread::Builder::new()
        .name("elg-gpu-image-release".into())
        .spawn(move || {
            for job in receiver {
                // A job that fails badly is one frame's release, and not the thread's end: its
                // delivery says that synchronization failed as it drops.
                let _ = catch_unwind(AssertUnwindSafe(|| job.run()));
            }
        })?;

    Ok(sender)
}

impl Job {
    fn run(self) {
        let Job {
            gpu,
            texture,
            image,
            layout,
            wait,
            release,
        } = self;

        let status = give_back(&gpu, image, layout);
        if status != ReleaseStatus::Ok {
            // Raw HAL barriers bypass wgpu's resource tracker: if the GPU did not finish, leak the
            // texture (vk::Image + dedicated vk::DeviceMemory) and producer semaphore before calling
            // `release.deliver` so neither normal return nor a panicking callback can free them.
            std::mem::forget(texture);
            release.deliver(status, None);
            return;
        }

        let told = VulkanRelease {
            fence_fd: None,
            old_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL.as_raw(),
            new_layout: layout.as_raw(),
        };

        release.deliver(status, Some(&told));

        // Only now that the barrier is finished may wgpu free the image and the producer semaphore.
        drop(texture);

        if let Some(wait) = wait {
            // SAFETY: the submission that waited for it is finished, as the status says.
            unsafe { wait.destroy(&gpu) };
        }
    }
}

/// Submits the barrier that releases the ownership of `image`, and waits for the GPU to be done
/// with it and with everything the renderer submitted before.
fn give_back(gpu: &Gpu, image: vk::Image, layout: vk::ImageLayout) -> ReleaseStatus {
    let submitted = barrier::submit(gpu, None, |raw, commands| {
        barrier::record_release(raw, commands, image, gpu.family, layout)
    });
    let Some(index) = submitted else {
        return ReleaseStatus::SyncFailed;
    };

    let wait = wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: Some(WAIT),
    };

    match gpu.device.poll(wait) {
        Ok(_) => ReleaseStatus::Ok,
        Err(_) => ReleaseStatus::SyncFailed,
    }
}
