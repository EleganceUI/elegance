//! One frame of the DX12 backend: its texture, its submission and its payload.

use super::super::frame::{FrameOps, ManagedFrame, producer_texture_descriptor};
use super::super::scopes::Scopes;
use super::resource::{make_fence, make_texture, shared_handle};
use super::{Hal, Shared};
use crate::{Config, Error};
use eleganceui::NativeFrame;
use elg_platform::gpu_image::{DxgiSharedHandle, SharedFence};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::Arc;
use windows::Win32::Graphics::Direct3D12::{ID3D12Fence, ID3D12Resource};

pub(super) struct Dx12Frame(ManagedFrame<Dx12Ops>);

impl Dx12Frame {
    pub fn new(shared: &Arc<Shared>, config: &Config) -> Result<Self, Error> {
        let resource = make_texture(&shared.native, config)?;
        let fence = make_fence(&shared.native)?;
        let texture_handle = shared_handle(&shared.native, &resource)?;
        let fence_handle = shared_handle(&shared.native, &fence)?;
        let size = config.extent();
        let scopes = Scopes::push(&shared.device);
        // SAFETY: the resource is a 2D texture of one level and one sample, of the size and the format
        // that the arguments say.
        let hal_texture = unsafe {
            wgpu::hal::dx12::Device::texture_from_raw(
                resource.clone(),
                config.format,
                wgpu::TextureDimension::D2,
                size,
                1,
                1,
                None,
            )
        };
        let view_formats = [config.format.add_srgb_suffix()];
        let desc = producer_texture_descriptor(config, &view_formats);
        // SAFETY: the texture is of this device and was made as `desc` says. It is in the common
        // state (which wgpu calls the present one), and not initialized, which wgpu clears where the
        // drawing does not write.
        let texture = unsafe {
            shared.device.create_texture_from_hal::<Hal>(
                hal_texture,
                &desc,
                wgpu::TextureUses::PRESENT,
                false,
            )
        };
        scopes.finish()?;

        Ok(Self(ManagedFrame::new(Dx12Ops {
            shared: shared.clone(),
            texture,
            resource,
            fence,
            texture_handle,
            fence_handle,
            size: (config.width, config.height),
            format: config.format,
            fence_value: 0,
        })))
    }

    pub fn into_shared_image(self) -> Box<dyn crate::backend::SharedImage> {
        Box::new(self.0)
    }
}

struct Dx12Ops {
    shared: Arc<Shared>,
    texture: wgpu::Texture,
    /// A reference of our own to the resource, whatever wgpu does with its own.
    resource: ID3D12Resource,
    fence: ID3D12Fence,
    texture_handle: OwnedHandle,
    fence_handle: OwnedHandle,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    fence_value: u64,
}

/// The signal of the fence, staged on the queue for the next submission, taken back if it is not used.
struct Staged<'a> {
    queue: &'a wgpu::Queue,
    fence: &'a ID3D12Fence,
}

impl Staged<'_> {
    /// Whether the signal is still waiting: no submission took it.
    fn remove(&self) -> bool {
        // SAFETY: the queue is only read, while the guard is held.
        unsafe { self.queue.as_hal::<Hal>() }
            .is_some_and(|queue| queue.remove_signal_fence(self.fence))
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        // The drawing may unwind, and a submission may be refused: the signal must not stay for the
        // next submission, which is another frame's.
        self.remove();
    }
}

impl FrameOps for Dx12Ops {
    type Staged<'a> = Staged<'a>;

    fn device(&self) -> &wgpu::Device {
        &self.shared.device
    }

    fn queue(&self) -> &wgpu::Queue {
        &self.shared.queue
    }

    fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    fn handover_state(&self) -> Option<wgpu::TextureUses> {
        // The common state, which is the one that the renderer opens it in; wgpu names it presenting.
        Some(wgpu::TextureUses::PRESENT)
    }

    fn stage_signal(&self) -> Result<(Self::Staged<'_>, bool), Error> {
        let staged = Staged {
            queue: &self.shared.queue,
            fence: &self.fence,
        };
        let next_value = self.fence_value.saturating_add(1);

        {
            // SAFETY: the queue is only read, while the guard is held.
            let queue = unsafe { self.shared.queue.as_hal::<Hal>() }
                .ok_or(Error::Unsupported(wgpu::Backend::Dx12))?;

            queue.add_signal_fence(self.fence.clone(), next_value);
        }

        Ok((staged, true))
    }

    fn finish_staged(staged: Self::Staged<'_>) -> bool {
        let signalled = !staged.remove();

        drop(staged);

        signalled
    }

    fn on_submitted(&mut self, _signalled: bool) -> Result<bool, Error> {
        self.fence_value = self.fence_value.saturating_add(1);

        Ok(true)
    }

    fn payload(&self, gpu_wait: bool) -> Box<dyn NativeFrame> {
        let fence = SharedFence {
            handle: self.fence_handle.as_raw_handle() as usize,
            value: self.fence_value,
        };

        Box::new(DxgiSharedHandle {
            texture_handle: self.texture_handle.as_raw_handle() as usize,
            producer_fence: gpu_wait.then_some(fence),
        })
    }

    fn leak_in_flight(&mut self) {
        // The GPU may still use the texture and signal the fence: they are never released.
        std::mem::forget(self.resource.clone());
        std::mem::forget(self.fence.clone());
    }
}
