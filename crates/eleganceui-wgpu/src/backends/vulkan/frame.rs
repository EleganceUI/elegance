//! One frame of the Vulkan backend: its texture, its submission and its payload.

use super::super::frame::{FrameOps, ManagedFrame, producer_texture_descriptor};
use super::super::scopes::Scopes;
use super::allocation::Allocation;
use super::signal::Signal;
use super::{HANDOVER, Hal, IMAGE_USAGE, release};
use crate::{Config, Error};
use ash::vk;
use eleganceui::NativeFrame;
use elg_platform::gpu_image::VulkanOpaqueFd;
use std::sync::Arc;

pub(super) struct VulkanFrame(ManagedFrame<VulkanOps>);

impl VulkanFrame {
    /// A frame in the memory of `allocation`, with a texture of the device made of it.
    pub fn new(allocation: Allocation, config: &Config) -> Result<Self, Error> {
        let allocation = Arc::new(allocation);
        let signal = Signal::new(&allocation.context)?;
        let texture = wrap(&allocation, config)?;

        Ok(Self(ManagedFrame::new(VulkanOps {
            allocation,
            signal,
            texture,
            made_for: (config.width, config.height, config.format),
            taken_back: false,
        })))
    }

    pub fn into_shared_image(self) -> Box<dyn crate::backend::SharedImage> {
        Box::new(self.0)
    }
}

struct VulkanOps {
    allocation: Arc<Allocation>,
    /// The end of the work of this frame, where the device can say it to the renderer.
    signal: Option<Signal>,
    texture: wgpu::Texture,
    /// The size and the format the image was made for: what it can be drawn into again at.
    made_for: (u32, u32, wgpu::TextureFormat),
    /// Whether the image comes back from the renderer, and has to be taken back from it.
    taken_back: bool,
}

impl VulkanOps {
    fn context(&self) -> &super::Context {
        &self.allocation.context
    }
}

/// Wraps the image as a texture of the device. The texture keeps the allocation alive as long as
/// wgpu has work that refers to it. The image can be wrapped again and again, once for each frame:
/// wgpu does not own it.
fn wrap(allocation: &Arc<Allocation>, config: &Config) -> Result<wgpu::Texture, Error> {
    let context = &allocation.context;
    let size = config.extent();
    let view_formats = [config.format.add_srgb_suffix()];
    let hal_desc = wgpu::hal::TextureDescriptor {
        label: Some("eleganceui-wgpu image"),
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
    let desc = producer_texture_descriptor(config, &view_formats);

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

    let scopes = Scopes::push(&context.device);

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

    scopes.finish()?;

    debug_assert!(IMAGE_USAGE.contains(vk::ImageUsageFlags::SAMPLED));

    Ok(texture)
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

impl FrameOps for VulkanOps {
    type Staged<'a> = Option<Staged<'a>>;

    fn device(&self) -> &wgpu::Device {
        &self.context().device
    }

    fn queue(&self) -> &wgpu::Queue {
        &self.context().queue
    }

    fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    fn size(&self) -> (u32, u32) {
        (self.made_for.0, self.made_for.1)
    }

    fn format(&self) -> wgpu::TextureFormat {
        self.made_for.2
    }

    fn handover_state(&self) -> Option<wgpu::TextureUses> {
        // The image is in the layout that is handed over, as wgpu tracks it.
        Some(wgpu::TextureUses::RESOURCE)
    }

    fn wrap_submission(
        &self,
        drawn: wgpu::CommandBuffer,
    ) -> Result<Vec<wgpu::CommandBuffer>, Error> {
        let context = self.context();
        let handover = release::encoder(
            &context.device,
            &context.raw,
            context.family,
            self.allocation.image,
        )
        .ok_or_else(|| Error::Device("the handover could not be recorded".into()))?;
        // An image that came back from the renderer is taken back before it is drawn into.
        let take_back = match self.taken_back {
            true => Some(
                release::acquire_encoder(
                    &context.device,
                    &context.raw,
                    context.family,
                    self.allocation.image,
                )
                .ok_or_else(|| Error::Device("the take back could not be recorded".into()))?,
            ),
            false => None,
        };

        Ok(take_back.into_iter().chain([drawn, handover]).collect())
    }

    fn stage_signal(&self) -> Result<(Self::Staged<'_>, bool), Error> {
        let context = self.context();
        let staged = self.signal.as_ref().map(|signal| Staged {
            queue: &context.queue,
            semaphore: signal.semaphore,
        });

        if let Some(staged) = &staged {
            // SAFETY: the queue is only read, while the guard is held.
            let queue = unsafe { context.queue.as_hal::<Hal>() }
                .ok_or(Error::Unsupported(wgpu::Backend::Vulkan))?;

            queue.add_signal_semaphore(staged.semaphore, None);
        }

        let expected = staged.is_some();

        Ok((staged, expected))
    }

    fn finish_staged(staged: Self::Staged<'_>) -> bool {
        let signalled = match &staged {
            Some(staged) => !staged.remove(),
            None => false,
        };

        drop(staged);

        signalled
    }

    fn on_submitted(&mut self, signalled: bool) -> Result<bool, Error> {
        Ok(signalled)
    }

    fn wait_before_renew(&self) -> bool {
        true
    }

    /// Draws into the image again: a new texture of the device for it, and a new signal.
    fn renew(&mut self, config: &Config) -> Result<(), Error> {
        let signal = Signal::new(&self.allocation.context)?;
        let texture = wrap(&self.allocation, config)?;

        self.signal = signal;
        self.texture = texture;
        self.taken_back = true;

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
                self.signal.as_ref().map(Signal::fd)
            } else {
                None
            },
        })
    }

    fn leak_in_flight(&mut self) {
        // The GPU may still use the image and signal the semaphore: they are never destroyed.
        std::mem::forget(self.allocation.clone());
        if let Some(signal) = self.signal.take() {
            std::mem::forget(signal);
        }
    }
}
