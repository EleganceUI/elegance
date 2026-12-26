//! DX12: the memory is a committed texture that is shared as an NT handle, and the end of the
//! producer's work is a shared fence, as another handle, that the renderer's queue waits for on the
//! GPU.
//!
//! The renderer opens the handles (`elg_platform::gpu_image::DxgiSharedHandle`), and gives the frame
//! back once its own GPU work with it is done.

mod frame;
mod resource;

use super::ready::ready;
use crate::backend::{Backend, Opened, Producer, SharedImage};
use crate::{Config, Error};
use frame::Dx12Frame;
use std::sync::Arc;
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::core::Interface;

type Hal = wgpu::hal::api::Dx12;

pub(crate) struct Dx12;

impl Backend for Dx12 {
    fn api(&self) -> wgpu::Backend {
        wgpu::Backend::Dx12
    }

    fn open(&self, adapter: &wgpu::Adapter) -> Result<Opened, Error> {
        let mut required_limits = wgpu::Limits::default().or_worse_values_from(&adapter.limits());
        // Cap DX12's preallocated CBV/SRV/UAV descriptor heap (~2 MiB vs ~61 MiB for 1,000,000).
        required_limits.max_non_sampler_bindings =
            required_limits.max_non_sampler_bindings.min(32_768);

        let descriptor = wgpu::DeviceDescriptor {
            label: Some("eleganceui-wgpu"),
            required_limits,
            // Use smaller GPU suballocator blocks (8 MiB device / 4 MiB host) for embedded views.
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let (device, queue) = ready(adapter.request_device(&descriptor))?.map_err(Error::device)?;
        let producer = Dx12Producer::new(device.clone(), queue)?;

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
        Ok(Box::new(Dx12Producer::new(device.clone(), queue.clone())?))
    }
}

struct Dx12Producer(Arc<Shared>);

/// What the frames of one device share.
struct Shared {
    device: wgpu::Device,
    queue: wgpu::Queue,
    native: ID3D12Device,
}

impl Dx12Producer {
    /// Checks that the device and the queue are a DX12 pair, and takes the native device.
    fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, Error> {
        // SAFETY: the device and the queue are only read, while the guards are held.
        let hal_device =
            unsafe { device.as_hal::<Hal>() }.ok_or(Error::Unsupported(wgpu::Backend::Dx12))?;
        let hal_queue =
            unsafe { queue.as_hal::<Hal>() }.ok_or(Error::Unsupported(wgpu::Backend::Dx12))?;
        let native = hal_device.raw_device().clone();
        let mut of_queue = None::<ID3D12Device>;

        // SAFETY: the queue is a live one, and the call writes the device of it.
        unsafe { hal_queue.as_raw().GetDevice(&mut of_queue) }.map_err(Error::device)?;

        let of_queue = of_queue.ok_or(Error::InvalidConfig)?;
        // Compared as COM identities, not as the pointers of interfaces, which may differ for one
        // object.
        let expected = native
            .cast::<windows::core::IUnknown>()
            .map_err(Error::device)?;
        let actual = of_queue
            .cast::<windows::core::IUnknown>()
            .map_err(Error::device)?;

        if expected.as_raw() != actual.as_raw() {
            return Err(Error::InvalidConfig);
        }

        drop((hal_device, hal_queue));

        Ok(Self(Arc::new(Shared {
            device,
            queue,
            native,
        })))
    }
}

impl Producer for Dx12Producer {
    fn max_dimension(&self) -> u32 {
        self.0.device.limits().max_texture_dimension_2d
    }

    fn create(&self, config: &Config) -> Result<Box<dyn SharedImage>, Error> {
        let frame = Dx12Frame::new(&self.0, config)?;

        Ok(frame.into_shared_image())
    }
}
