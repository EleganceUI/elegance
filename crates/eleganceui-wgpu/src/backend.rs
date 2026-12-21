//! What a platform implements for the bridge: the one place a graphics API is known.
//!
//! The core of the crate (`engine`) bounds the frames, publishes them and takes them back; it
//! calls only what is here. A [`Backend`] opens a producer device for an adapter of its API, and
//! the [`Producer`] it makes shares images: each is a [`SharedImage`] that is drawn into, submitted,
//! and described to the renderer of Elegance by a payload of its platform.

use crate::{Config, Error};
use eleganceui::NativeFrame;

/// What the user's drawing is given: the device, a fresh encoder and the texture to draw into.
pub(crate) type Encode<'a> =
    dyn FnMut(&wgpu::Device, &mut wgpu::CommandEncoder, &wgpu::Texture) + 'a;

/// A graphics API that images can be shared with. A backend is registered once, in `registry.rs`.
pub(crate) trait Backend: Send + Sync {
    /// The API of the adapters this backend opens devices for.
    fn api(&self) -> wgpu::Backend;

    /// Opens a device of this API for `adapter`, enabling what sharing needs and wgpu does not
    /// (extensions of the instance or the device, through `wgpu::hal`).
    fn open(&self, adapter: &wgpu::Adapter) -> Result<Opened, Error>;

    /// Takes a device that the caller opened, if it has what sharing needs.
    ///
    /// # Safety
    ///
    /// `device` and `queue` are one pair, and nothing else submits to the queue during the calls
    /// of the producer (what `Bridge::from_device` asks of its caller).
    unsafe fn attach(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Box<dyn Producer>, Error>;
}

/// A device that a backend opened, with what shares images on it.
pub(crate) struct Opened {
    pub device: wgpu::Device,
    pub producer: Box<dyn Producer>,
}

/// Makes the shareable images of one device.
pub(crate) trait Producer: Send + Sync {
    /// The largest side of an image that the device makes.
    fn max_dimension(&self) -> u32;

    /// Makes an image of the size and the format of `config`, in memory of its own. The core asks
    /// for one only where none that was given back can be drawn into again
    /// ([`SharedImage::refresh`]). The format is a valid one.
    fn create(&self, config: &Config) -> Result<Box<dyn SharedImage>, Error>;
}

/// One image in memory that the renderer can import, from the drawing of the producer to the end.
///
/// An image that is dropped waits for the GPU to finish what it submitted, where it can, and
/// leaves what the GPU may still use alone (leaks it) where it cannot: dropping is always safe.
pub(crate) trait SharedImage: Send {
    /// Runs `encode` for the texture of the image on a new encoder, adds what the platform needs to
    /// hand the image over, and submits it. Says whether the platform will signal the end of the work
    /// on the GPU, for the renderer to wait for (a semaphore, a fence); when it will not,
    /// [`wait`](Self::wait) must be called before the image is published.
    fn submit(&mut self, encode: &mut Encode<'_>) -> Result<bool, Error>;

    /// Waits on the CPU until what was submitted is finished.
    fn wait(&mut self) -> Result<(), Error>;

    /// What the renderer imports. With `gpu_wait` it is told to wait for the signal of the work;
    /// without, the work is finished already (see [`wait`](Self::wait)). It borrows from the image,
    /// which must stay as it is until the frame is accepted or given back.
    fn payload(&self, gpu_wait: bool) -> Box<dyn NativeFrame>;

    /// Makes an image that the renderer is done with ready to be drawn into again for `config`,
    /// instead of making a new one: the memory stays, and what was per frame (a semaphore, a
    /// texture of the device) is made again. False where it cannot be reused (another size or
    /// format, or the platform does not recycle), and the image is then freed.
    fn refresh(&mut self, config: &Config) -> bool {
        let _ = config;

        false
    }
}
