//! One frame of the Vulkan backend: its texture, its submission and its payload.

use super::allocation::Allocation;
use super::{HANDOVER, Hal, IMAGE_USAGE, release};
use crate::backend::{Encode, SharedImage};
use crate::{Config, Error};
use ash::vk;
use elegance::NativeFrame;
use elg_platform::gpu_image::VulkanOpaqueFd;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

/// How long the GPU is waited for to finish the work of a frame.
const WAIT: Duration = Duration::from_secs(5);

pub(super) struct VulkanFrame {
    allocation: Arc<Allocation>,
    texture: wgpu::Texture,
    submitted: Option<wgpu::SubmissionIndex>,
    finished: bool,
}

impl VulkanFrame {
    /// Wraps the image as a texture of the device. The texture keeps the allocation alive as long as
    /// wgpu has work that refers to it.
    pub fn new(allocation: Allocation, config: &Config) -> Result<Self, Error> {
        let allocation = Arc::new(allocation);
        let context = &allocation.context;
        let size = config.extent();
        let view_formats = [config.format.add_srgb_suffix()];
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("elegance-wgpu image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: config.format,
            usage: wgpu::TextureUses::COPY_DST
                | wgpu::TextureUses::COLOR_TARGET
                | wgpu::TextureUses::RESOURCE,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            texture_binding_view_dimension: None,
            view_formats: view_formats.to_vec(),
        };
        let desc = wgpu::TextureDescriptor {
            label: hal_desc.label,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: config.format,
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING,
            texture_binding_view_dimension: None,
            view_formats: &view_formats,
        };

        // SAFETY: the device is only read, while the guard is held.
        let hal = unsafe { context.device.as_hal::<Hal>() }
            .ok_or(Error::Unsupported(wgpu::Backend::Vulkan))?;
        let keep = allocation.clone();

        // SAFETY: the image was made as `hal_desc` says (its usage is the one of `IMAGE_USAGE`), on this
        // device; its memory stays until the callback runs, which drops the last reference to it.
        let hal_texture = unsafe {
            hal.texture_from_raw(
                allocation.image,
                &hal_desc,
                Some(Box::new(move || drop(keep))),
                wgpu::hal::vulkan::TextureMemory::External,
            )
        };

        drop(hal);

        // SAFETY: the texture is of this device and was made as `desc` says; it is not initialized,
        // and the image is in the layout `UNDEFINED`, which `UNINITIALIZED` stands for.
        let texture = unsafe {
            context.device.create_texture_from_hal::<Hal>(
                hal_texture,
                &desc,
                wgpu::TextureUses::UNINITIALIZED,
                false,
            )
        };

        debug_assert!(IMAGE_USAGE.contains(vk::ImageUsageFlags::SAMPLED));

        Ok(Self {
            allocation,
            texture,
            submitted: None,
            finished: false,
        })
    }

    fn context(&self) -> &super::Context {
        &self.allocation.context
    }
}

/// Error scopes of the device around one submission, popped to say what went wrong in it.
struct Scopes(Vec<wgpu::ErrorScopeGuard>);

impl Scopes {
    fn push(device: &wgpu::Device) -> Self {
        Self(vec![
            device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
            device.push_error_scope(wgpu::ErrorFilter::Validation),
        ])
    }

    /// The first error, if there was one. A scope that is not finished counts as an error.
    fn finish(mut self) -> Result<(), Error> {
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

/// A signal that is staged on the queue for the next submission, taken back if it is not used.
struct Staged<'a> {
    queue: &'a wgpu::Queue,
    semaphore: vk::Semaphore,
}

impl Staged<'_> {
    /// Whether the signal is still waiting: no submission took it.
    fn remove(&self) -> bool {
        // SAFETY: the queue is only read, while the guard is held.
        unsafe { self.queue.as_hal::<Hal>() }
            .is_some_and(|queue| queue.remove_signal_semaphore(self.semaphore))
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        // The drawing may unwind, and a submission may be refused: the signal must not stay for the
        // next submission, which is another frame's.
        self.remove();
    }
}

impl SharedImage for VulkanFrame {
    fn submit(&mut self, encode: &mut Encode<'_>) -> Result<bool, Error> {
        let context = self.allocation.context.clone();
        let device = &context.device;
        let scopes = Scopes::push(device);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("elegance-wgpu frame"),
        });

        encode(device, &mut encoder, &self.texture);

        // The image is in the layout that is handed over, as wgpu tracks it.
        encoder.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::TextureTransition {
                texture: &self.texture,
                selector: None,
                state: wgpu::TextureUses::RESOURCE,
            }),
        );

        let drawn = encoder.finish();
        let handover =
            release::encoder(device, &context.raw, context.family, self.allocation.image)
                .ok_or_else(|| Error::Device("the handover could not be recorded".into()))?;
        let staged = self.allocation.semaphore.map(|semaphore| Staged {
            queue: &context.queue,
            semaphore,
        });

        if let Some(staged) = &staged {
            // SAFETY: the queue is only read, while the guard is held.
            let queue = unsafe { context.queue.as_hal::<Hal>() }
                .ok_or(Error::Unsupported(wgpu::Backend::Vulkan))?;

            queue.add_signal_semaphore(staged.semaphore, None);
        }

        let index = context.queue.submit([drawn, handover]);

        // From here the GPU may use the image, so it is waited for before it is freed.
        let refused = index.is_none();

        self.submitted = index;

        let signalled = match &staged {
            Some(staged) => !staged.remove(),
            None => false,
        };

        drop(staged);
        scopes.finish()?;

        if refused {
            return Err(Error::Device("the submission was refused".into()));
        }

        Ok(signalled)
    }

    fn wait(&mut self) -> Result<(), Error> {
        let Some(index) = self.submitted.clone() else {
            return Ok(());
        };
        let wait = wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(WAIT),
        };

        self.context()
            .device
            .poll(wait)
            .map_err(|error| Error::Device(format!("waiting for the GPU: {error}")))?;

        self.finished = true;

        Ok(())
    }

    fn payload(&self, gpu_wait: bool) -> Box<dyn NativeFrame> {
        let allocation = &self.allocation;
        let layout = HANDOVER.as_raw();

        Box::new(VulkanOpaqueFd {
            memory_fd: allocation.memory_fd(),
            image_flags: vk::ImageCreateFlags::MUTABLE_FORMAT.as_raw(),
            image_usage: IMAGE_USAGE.as_raw(),
            image_tiling: vk::ImageTiling::OPTIMAL.as_raw(),
            external_handle_types: vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD.as_raw(),
            memory_type_index: allocation.memory_type,
            allocation_size: allocation.size,
            dedicated_allocation: true,
            old_layout: layout,
            new_layout: layout,
            producer_fence_fd: if gpu_wait {
                allocation.semaphore_fd()
            } else {
                None
            },
        })
    }
}

impl Drop for VulkanFrame {
    fn drop(&mut self) {
        if self.submitted.is_some() && !self.finished && self.wait().is_err() {
            // The GPU may still use the image and signal the semaphore: they are never destroyed.
            std::mem::forget(self.allocation.clone());
        }
    }
}
