//! Metal: the memory is an IOSurface that a Metal texture is made over, and the end of the producer's
//! work is a shared event that the renderer's queue waits for on the GPU.
//!
//! The renderer imports the surface (`elg_platform::gpu_image::IoSurfaceFrame`), and gives the frame
//! back once its own GPU work with it is done.

mod frame;
mod surface;

use super::ready::ready;
use crate::backend::{Backend, Opened, Producer, SharedImage};
use crate::{Config, Error};
use frame::MetalFrame;
use objc2_metal::MTLCommandQueue;
use std::sync::Arc;

type Hal = wgpu::hal::api::Metal;

pub(crate) struct Metal;

impl Backend for Metal {
    fn api(&self) -> wgpu::Backend {
        wgpu::Backend::Metal
    }

    fn open(&self, adapter: &wgpu::Adapter) -> Result<Opened, Error> {
        let mut required_limits = wgpu::Limits::default().or_worse_values_from(&adapter.limits());
        required_limits.max_non_sampler_bindings =
            required_limits.max_non_sampler_bindings.min(32_768);

        let descriptor = wgpu::DeviceDescriptor {
            label: Some("eleganceui-wgpu"),
            required_limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let (device, queue) = ready(adapter.request_device(&descriptor))?.map_err(Error::device)?;
        let producer = MetalProducer::new(device.clone(), queue)?;

        Ok(Opened {
            device,
            producer: Box::new(producer),
        })
    }

    unsafe fn attach(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Box<dyn Producer>, Error> {
        Ok(Box::new(MetalProducer::new(device.clone(), queue.clone())?))
    }
}

struct MetalProducer(Arc<Shared>);

/// What the frames of one device share.
struct Shared {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl MetalProducer {
    /// Checks that the device and the queue are a Metal pair.
    fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, Error> {
        {
            // SAFETY: the device and the queue are only read, while the guards are held.
            let hal_device = unsafe { device.as_hal::<Hal>() }
                .ok_or(Error::Unsupported(wgpu::Backend::Metal))?;
            let hal_queue =
                unsafe { queue.as_hal::<Hal>() }.ok_or(Error::Unsupported(wgpu::Backend::Metal))?;
            let of_queue = hal_queue.as_raw().device();

            if !std::ptr::eq(&**hal_device.raw_device(), &*of_queue) {
                return Err(Error::InvalidConfig);
            }
        }

        Ok(Self(Arc::new(Shared { device, queue })))
    }
}

impl Producer for MetalProducer {
    fn max_dimension(&self) -> u32 {
        self.0.device.limits().max_texture_dimension_2d
    }

    fn create(&self, config: &Config) -> Result<Box<dyn SharedImage>, Error> {
        let frame = MetalFrame::new(&self.0.device, &self.0.queue, config)?;

        Ok(frame.into_shared_image())
    }
}
