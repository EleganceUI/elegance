//! One frame of the Metal backend: its texture, its submission and its payload.

use super::Hal;
use super::surface::{make_surface, make_texture};
use crate::backend::{Encode, SharedImage};
use crate::{Config, Error};
use eleganceui::NativeFrame;
use elg_platform::gpu_image::{IoSurfaceFrame, SharedEvent};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CFRetained;
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{MTLDevice, MTLSharedEvent};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

type Event = Retained<ProtocolObject<dyn MTLSharedEvent>>;

/// How long the GPU is waited for to finish the work of a frame.
const WAIT: Duration = Duration::from_secs(5);

/// What a frame holds of Metal. A surface is safe to use from any thread, and so is a shared event
/// (it is what the API is for); wgpu's own handles are `Send` already.
struct Native {
    surface: CFRetained<IOSurfaceRef>,
    event: Event,
}

// SAFETY: see above.
unsafe impl Send for Native {}

pub(super) struct MetalFrame {
    native: Native,
    texture: wgpu::Texture,
    device: wgpu::Device,
    queue: wgpu::Queue,
    submitted: Option<wgpu::SubmissionIndex>,
    finished: bool,
}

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

        Ok(Self {
            native: Native { surface, event },
            texture,
            device: device.clone(),
            queue: queue.clone(),
            submitted: None,
            finished: false,
        })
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

impl SharedImage for MetalFrame {
    fn submit(&mut self, encode: &mut Encode<'_>) -> Result<bool, Error> {
        let scopes = Scopes::push(&self.device);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("eleganceui-wgpu frame"),
            });

        encode(&self.device, &mut encoder, &self.texture);

        let commands = encoder.finish();
        let staged = Staged {
            queue: &self.queue,
            event: &self.native.event,
        };

        {
            // SAFETY: the queue is only read, while the guard is held.
            let queue = unsafe { self.queue.as_hal::<Hal>() }
                .ok_or(Error::Unsupported(wgpu::Backend::Metal))?;

            queue.add_signal_event(self.native.event.clone(), 1);
        }

        let index = self.queue.submit([commands]);
        let refused = index.is_none();

        // From here the GPU may use the surface, so it is waited for before it is freed.
        self.submitted = index;

        let signalled = !staged.remove();

        drop(staged);
        scopes.finish()?;

        if refused || !signalled {
            return Err(Error::Device("the submission was refused".into()));
        }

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

        self.device
            .poll(wait)
            .map_err(|error| Error::Device(format!("waiting for the GPU: {error}")))?;

        self.finished = true;

        Ok(())
    }

    fn payload(&self, gpu_wait: bool) -> Box<dyn NativeFrame> {
        let surface = CFRetained::as_ptr(&self.native.surface).as_ptr() as usize;
        let event = Retained::as_ptr(&self.native.event) as *const () as usize;

        Box::new(IoSurfaceFrame {
            surface,
            producer_event: gpu_wait.then_some(SharedEvent { event, value: 1 }),
        })
    }
}

impl Drop for MetalFrame {
    fn drop(&mut self) {
        if self.submitted.is_some() && !self.finished && self.wait().is_err() {
            // The GPU may still use the surface and signal the event: they are never released.
            std::mem::forget(self.native.surface.clone());
            std::mem::forget(self.native.event.clone());
        }
    }
}
