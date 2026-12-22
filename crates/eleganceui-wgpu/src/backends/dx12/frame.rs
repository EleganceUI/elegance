//! One frame of the DX12 backend: its texture, its submission and its payload.

use super::super::scopes::Scopes;
use super::resource::{make_fence, make_texture, shared_handle};
use super::{Hal, Shared};
use crate::backend::{Encode, SharedImage};
use crate::{Config, Error};
use eleganceui::NativeFrame;
use elg_platform::gpu_image::{DxgiSharedHandle, SharedFence};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Graphics::Direct3D12::{ID3D12Fence, ID3D12Resource};

/// How long the GPU is waited for to finish the work of a frame.
const WAIT: Duration = Duration::from_secs(5);

pub(super) struct Dx12Frame {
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
    submitted: Option<wgpu::SubmissionIndex>,
    finished: bool,
}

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
        let desc = wgpu::TextureDescriptor {
            label: Some("eleganceui-wgpu image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: config.format,
            usage: wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING,
            texture_binding_view_dimension: None,
            view_formats: &[config.format.add_srgb_suffix()],
        };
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

        Ok(Self {
            shared: shared.clone(),
            texture,
            resource,
            fence,
            texture_handle,
            fence_handle,
            size: (config.width, config.height),
            format: config.format,
            fence_value: 0,
            submitted: None,
            finished: false,
        })
    }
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

impl SharedImage for Dx12Frame {
    fn submit(&mut self, encode: &mut Encode<'_>) -> Result<bool, Error> {
        let device = self.shared.device.clone();
        let scopes = Scopes::push(&device);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("eleganceui-wgpu frame"),
        });

        encode(&device, &mut encoder, &self.texture);

        // The common state, which is the one that the renderer opens it in; wgpu names it presenting.
        encoder.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::TextureTransition {
                texture: &self.texture,
                selector: None,
                state: wgpu::TextureUses::PRESENT,
            }),
        );

        let commands = encoder.finish();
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

        let index = self.shared.queue.submit([commands]);
        let refused = index.is_none();

        // From here the GPU may use the texture, so it is waited for before it is freed.
        self.submitted = index;

        let signalled = !staged.remove();

        drop(staged);
        scopes.finish()?;

        if refused || !signalled {
            return Err(Error::Device("the submission was refused".into()));
        }

        self.fence_value = next_value;

        Ok(true)
    }

    fn wait(&mut self) -> Result<(), Error> {
        let Some(index) = self.submitted.clone() else {
            return Ok(());
        };
        let wait = wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(WAIT),
        };

        self.shared
            .device
            .poll(wait)
            .map_err(|error| Error::Device(format!("waiting for the GPU: {error}")))?;

        self.finished = true;

        Ok(())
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

    fn refresh(&mut self, config: &Config) -> bool {
        if (config.width, config.height) != self.size || config.format != self.format {
            return false;
        }

        // Reuse the shared D3D12 resource, fence, and handles with the next monotonic fence value.
        self.submitted = None;
        self.finished = false;

        true
    }
}

impl Drop for Dx12Frame {
    fn drop(&mut self) {
        if self.submitted.is_some() && !self.finished && self.wait().is_err() {
            // The GPU may still use the texture and signal the fence: they are never released.
            std::mem::forget(self.resource.clone());
            std::mem::forget(self.fence.clone());
        }
    }
}
