//! Vulkan: the memory is exported as an opaque file descriptor, and where the device can, the end of
//! the producer's work is a binary semaphore that the renderer waits for on the GPU (one
//! semaphore for each frame, also exported as a descriptor). Without semaphores the producer waits
//! on the CPU for its own work before the frame is published, and the renderer waits for nothing.
//!
//! The images are kept, and drawn into again once the renderer has given them back (see
//! `SharedImage::refresh`).
//!
//! The renderer imports the image from the fields of the payload alone, so the image here is made as
//! it makes its own (`elg_platform::gpu_image::VulkanOpaqueFd` says how), and is handed over released
//! to the external queue family in `SHADER_READ_ONLY_OPTIMAL`.

mod allocation;
mod context;
mod frame;
mod release;
mod signal;

use crate::backend::{Backend, Opened, Producer};
use crate::{Config, Error};
use allocation::Allocation;
use ash::vk;
use context::Context;
use frame::VulkanFrame;
use std::sync::Arc;

type Hal = wgpu::hal::api::Vulkan;

pub(crate) struct Vulkan;

impl Backend for Vulkan {
    fn api(&self) -> wgpu::Backend {
        wgpu::Backend::Vulkan
    }

    fn open(&self, adapter: &wgpu::Adapter) -> Result<Opened, Error> {
        let (device, queue) = context::open_device(adapter)?;
        let context = Context::new(device.clone(), queue)?;

        Ok(Opened {
            device,
            producer: Box::new(VulkanProducer(Arc::new(context))),
        })
    }

    unsafe fn attach(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Box<dyn Producer>, Error> {
        let context = Context::new(device.clone(), queue.clone())?;

        Ok(Box::new(VulkanProducer(Arc::new(context))))
    }
}

struct VulkanProducer(Arc<Context>);

impl Producer for VulkanProducer {
    fn max_dimension(&self) -> u32 {
        self.0.max_dimension
    }

    fn create(&self, config: &Config) -> Result<Box<dyn crate::backend::SharedImage>, Error> {
        let allocation = Allocation::new(&self.0, config)?;
        let frame = VulkanFrame::new(allocation, config)?;

        Ok(frame.into_shared_image())
    }
}

/// The usage of the images: what is drawn into, copied into, and sampled by the renderer.
pub(crate) const IMAGE_USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::TRANSFER_DST.as_raw()
        | vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw()
        | vk::ImageUsageFlags::SAMPLED.as_raw(),
);

/// The layout the image is handed over in, which wgpu calls a resource state.
pub(crate) const HANDOVER: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;

/// The formats of an image: the one of the frame, and the sRGB one the renderer reads it in.
pub(crate) fn formats(format: wgpu::TextureFormat) -> (vk::Format, vk::Format) {
    if format == wgpu::TextureFormat::Bgra8Unorm {
        (vk::Format::B8G8R8A8_UNORM, vk::Format::B8G8R8A8_SRGB)
    } else {
        (vk::Format::R8G8B8A8_UNORM, vk::Format::R8G8B8A8_SRGB)
    }
}
