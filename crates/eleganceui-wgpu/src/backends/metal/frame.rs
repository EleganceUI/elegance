//! One frame of the Metal backend: its texture, its submission and its payload.

use super::super::frame::{FrameOps, ManagedFrame, producer_texture_descriptor};
use super::super::scopes::Scopes;
use super::Hal;
use super::surface::{make_surface, make_texture};
use crate::{Config, Error};
use eleganceui::NativeFrame;
use elg_platform::gpu_image::{IoSurfaceFrame, SharedEvent};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CFRetained;
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{MTLDevice, MTLSharedEvent};

type Event = Retained<ProtocolObject<dyn MTLSharedEvent>>;

/// What a frame holds of Metal. A surface is safe to use from any thread, and so is a shared event
/// (it is what the API is for); wgpu's own handles are `Send` already.
struct Native {
    surface: CFRetained<IOSurfaceRef>,
    event: Event,
}

// SAFETY: see above.
unsafe impl Send for Native {}

pub(super) struct MetalFrame(ManagedFrame<MetalOps>);

impl MetalFrame {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, config: &Config) -> Result<Self, Error> {
        let surface = make_surface(config)?;
        let metal = make_texture(device, &surface, config)?;
        let event = {
            // SAFETY: the device is only read, while the guard is held.
            let hal = unsafe { device.as_hal::<Hal>() }
                .ok_or(Error::Unsupported(wgpu::Backend::Metal))?;

            hal.raw_device().newSharedEvent().ok_or(Error::Allocation)?
        };
        let size = config.extent();
        let scopes = Scopes::push(device);
        // SAFETY: the texture is a 2D one of one level and one sample, of the size and the format
        // that the arguments say.
        let hal_texture = unsafe {
            wgpu::hal::metal::Device::texture_from_raw(
                metal,
                config.format,
                objc2_metal::MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width: size.width,
                    height: size.height,
                    depth: 1,
                },
                None,
            )
        };
        let view_formats = [config.format.add_srgb_suffix()];
        let desc = producer_texture_descriptor(config, &view_formats);
        // SAFETY: the texture is of this device and was made as `desc` says; it is not initialized,
        // which wgpu clears where the drawing does not write.
        let texture = unsafe {
            device.create_texture_from_hal::<Hal>(
                hal_texture,
                &desc,
                wgpu::TextureUses::UNINITIALIZED,
                false,
            )
        };
        scopes.finish()?;

        Ok(Self(ManagedFrame::new(MetalOps {
            native: Native { surface, event },
            texture,
            device: device.clone(),
            queue: queue.clone(),
            size: (config.width, config.height),
            format: config.format,
            event_value: 0,
        })))
    }

    pub fn into_shared_image(self) -> Box<dyn crate::backend::SharedImage> {
        Box::new(self.0)
    }
}

struct MetalOps {
    native: Native,
    texture: wgpu::Texture,
    device: wgpu::Device,
    queue: wgpu::Queue,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    event_value: u64,
}

/// The signal of the event, staged on the queue for the next submission, taken back if it is not used.
struct Staged<'a> {
    queue: &'a wgpu::Queue,
    event: &'a Event,
}

impl Staged<'_> {
    /// Whether the signal is still waiting: no submission took it.
    fn remove(&self) -> bool {
        // SAFETY: the queue is only read, while the guard is held.
        unsafe { self.queue.as_hal::<Hal>() }
            .is_some_and(|queue| queue.remove_signal_event(self.event))
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        // The drawing may unwind, and a submission may be refused: the signal must not stay for the
        // next submission, which is another frame's.
        self.remove();
    }
}

impl FrameOps for MetalOps {
    type Staged<'a> = Staged<'a>;

    fn device(&self) -> &wgpu::Device {
        &self.device
    }

    fn queue(&self) -> &wgpu::Queue {
        &self.queue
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

    fn stage_signal(&self) -> Result<(Self::Staged<'_>, bool), Error> {
        let staged = Staged {
            queue: &self.queue,
            event: &self.native.event,
        };
        let next_value = self.event_value.saturating_add(1);

        {
            // SAFETY: the queue is only read, while the guard is held.
            let queue = unsafe { self.queue.as_hal::<Hal>() }
                .ok_or(Error::Unsupported(wgpu::Backend::Metal))?;

            queue.add_signal_event(self.native.event.clone(), next_value);
        }

        Ok((staged, true))
    }

    fn finish_staged(staged: Self::Staged<'_>) -> bool {
        let signalled = !staged.remove();

        drop(staged);

        signalled
    }

    fn on_submitted(&mut self, _signalled: bool) -> Result<bool, Error> {
        self.event_value = self.event_value.saturating_add(1);

        Ok(true)
    }

    fn payload(&self, gpu_wait: bool) -> Box<dyn NativeFrame> {
        let surface = CFRetained::as_ptr(&self.native.surface).as_ptr() as usize;
        let event = Retained::as_ptr(&self.native.event) as *const () as usize;

        Box::new(IoSurfaceFrame {
            surface,
            producer_event: gpu_wait.then_some(SharedEvent {
                event,
                value: self.event_value,
            }),
        })
    }

    fn leak_in_flight(&mut self) {
        // The GPU may still use the surface and signal the event: they are never released.
        std::mem::forget(self.native.surface.clone());
        std::mem::forget(self.native.event.clone());
    }
}
