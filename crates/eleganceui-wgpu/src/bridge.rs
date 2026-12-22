//! The bridge: a device of the producer, and the frames that it publishes into an Elegance view.

use crate::backends::{backend_for, backend_of_device};
use crate::engine::Engine;
use crate::{Config, Error};
use eleganceui::GpuImage;

/// A producer device with the frames it shares with Elegance's renderer, and the bound on them.
///
/// The bridge moves to the thread that draws; the [`GpuImage`] that it shows in stays on the thread
/// of the UI, where [`Bridge::new`] returns it.
pub struct Bridge {
    device: wgpu::Device,
    pub(crate) engine: Engine,
    pub(crate) staging_belt: wgpu::util::StagingBelt,
}

const STAGING_CHUNK_BYTES: u64 = 64 * 1024;

impl Bridge {
    /// Opens a device of its own on `adapter`, and makes the image to show its frames in.
    ///
    /// The renderer of Elegance must draw on the same physical GPU (see [`request_adapter`](crate::request_adapter)).
    /// An adapter of an API that has no backend is `Error::Unsupported`, with its name.
    pub async fn new(adapter: &wgpu::Adapter, config: Config) -> Result<(Self, GpuImage), Error> {
        config.validate()?;

        let opened = backend_for(adapter)?.open(adapter)?;
        let (engine, image) = Engine::new(opened.producer, config)?;
        let bridge = Self {
            staging_belt: wgpu::util::StagingBelt::new(opened.device.clone(), STAGING_CHUNK_BYTES),
            device: opened.device,
            engine,
        };

        Ok((bridge, image))
    }

    /// Attaches a device that the caller opened, which must have what the platform shares images
    /// with (on Vulkan, `VK_KHR_external_memory_fd`, which wgpu enables where there is one;
    /// `VK_KHR_external_semaphore_fd` makes the renderer wait on the GPU instead of the CPU, and
    /// wgpu does not enable it).
    ///
    /// # Safety
    ///
    /// - `device` and `queue` are the pair of one `request_device` call.
    /// - The caller submits nothing to the queue, and uses no staged semaphore or signal of its
    ///   backend, during the calls that make frames (`copy_from`, `clear_color`, `render`,
    ///   `render_raw`).
    /// - Nothing destroys the device while a frame is shown or being made.
    pub unsafe fn from_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: Config,
    ) -> Result<(Self, GpuImage), Error> {
        config.validate()?;

        let backend = backend_of_device(&device)?;
        // SAFETY: as the caller promises.
        let producer = unsafe { backend.attach(&device, &queue) }?;
        let (engine, image) = Engine::new(producer, config)?;
        let bridge = Self {
            staging_belt: wgpu::util::StagingBelt::new(device.clone(), STAGING_CHUNK_BYTES),
            device,
            engine,
        };

        Ok((bridge, image))
    }

    /// The device that frames are drawn with: make the pipelines, buffers and textures of the
    /// drawing with it.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Sets the size of the frames from now on. The frames that exist keep theirs, and the image
    /// stays where it is: it shows the next frame at its new size. Zero, or more than the device
    /// makes, is `InvalidConfig` and leaves the size as it was.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        self.engine.resize(width, height)
    }

    pub(crate) fn config(&self) -> &Config {
        self.engine.config()
    }

    /// Chooses whether the images that the renderer gave back are drawn into again (the default) or
    /// freed and made new for every frame. For measuring what the reuse saves.
    #[doc(hidden)]
    pub fn set_recycling(&mut self, on: bool) {
        self.engine.set_recycling(on);
    }

    /// Shows nothing but black until the next frame, and lets go of the frame that was shown.
    pub fn clear(&self) {
        self.engine.clear();
    }

    /// How many frames are in use: being drawn, shown, still read by the renderer, or quarantined.
    /// Images that the renderer gave back and that wait to be drawn into again are not counted,
    /// though they hold their places in `Config::max_frames`.
    pub fn in_flight(&self) -> usize {
        self.engine.in_flight()
    }

    /// How many of those the renderer gave back in a state that it could not vouch for, so that
    /// they are kept for the life of the process (and keep their place in the budget).
    pub fn quarantined(&self) -> usize {
        self.engine.quarantined()
    }

    /// Draws a frame with `encode` and publishes it: the device, an encoder and the texture to draw
    /// into. Without a free place in the budget it is `Error::Busy`.
    ///
    /// # Safety
    ///
    /// Fill the whole image, with straight alpha and sRGB-encoded colour. Keep nothing that refers to
    /// the texture (a clone of it, a view, a bind group, a command buffer) beyond the call, and do
    /// not submit through another queue: the frame is the renderer's after it is published.
    pub unsafe fn render_raw(
        &mut self,
        mut encode: impl FnMut(&wgpu::Device, &mut wgpu::CommandEncoder, &wgpu::Texture),
    ) -> Result<(), Error> {
        self.engine.render(&mut encode)
    }
}
