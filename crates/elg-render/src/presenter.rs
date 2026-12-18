//! How the render thread shows a window's image, and a stand-in that shows it nowhere.

use crate::display::PixelRect;
use crate::gpu::{GpuContext, Shown, SurfacePresenter, Target};
use std::sync::{Arc, Mutex};

/// Shows the image of one window. The render thread owns it, and so every GPU object it holds.
pub trait Presenter: Send {
    /// Shows `image`, the window's whole image. `damage` is the part that changed since the last
    /// image shown, as a hint; empty for all of it.
    fn show(&mut self, context: &GpuContext, image: &Target, damage: &[PixelRect]) -> Shown;

    /// How many surfaces have been made. A new surface shows nothing of what the window showed.
    fn surfaces_made(&self) -> u64;

    /// Whether the last image shown made the window system build its swapchain again (a new size, or a
    /// surface that said it no longer fits), which is asked once for each image. The window system
    /// holds back nothing across swapchains, so what makes one for each image is to be paced.
    fn take_reconfigured(&mut self) -> bool {
        false
    }

    /// A surface that a device chosen after a loss must be able to present to, if there is one.
    fn compatible_surface(&self) -> Option<&wgpu::Surface<'static>> {
        None
    }
}

impl Presenter for SurfacePresenter {
    fn show(&mut self, context: &GpuContext, image: &Target, damage: &[PixelRect]) -> Shown {
        SurfacePresenter::show(self, context, image, damage)
    }

    fn surfaces_made(&self) -> u64 {
        SurfacePresenter::surfaces_made(self)
    }

    fn take_reconfigured(&mut self) -> bool {
        SurfacePresenter::take_reconfigured(self)
    }

    fn compatible_surface(&self) -> Option<&wgpu::Surface<'static>> {
        Some(self.surface())
    }
}

/// What an [`OffscreenPresenter`] has shown, for whoever looks at it from another thread.
#[derive(Debug, Default)]
pub struct Record {
    /// How many images were shown.
    pub count: u64,
    /// The pixels of the last image, as sRGB-encoded RGBA, rows from the top.
    pub pixels: Vec<u8>,
    /// Its size.
    pub size: (u32, u32),
    /// The damage the last image was given.
    pub damage: Vec<PixelRect>,
    /// How many surfaces there have been.
    pub surfaces: u64,
    /// Set to have the next image not shown, as for a surface that was lost: a new surface is made.
    pub lose_surface: bool,
    /// Set to have the next image not shown, as for a surface that is not ready: no new surface.
    pub skip_next: bool,
    /// Set to a generation of the device to have no image shown until the device is that new: a
    /// surface that is not ready until the device has been replaced.
    pub skip_before_generation: Option<u64>,
    /// How long showing an image takes, as a screen that is slow to take one does: the presenter waits this
    /// long after it has kept the image, without the record locked.
    pub show_delay: std::time::Duration,
    /// Set to have every image shown count as one that made the swapchain again, as a surface does that
    /// says at every image that it no longer fits.
    pub reconfigure_always: bool,
}

/// A presenter that keeps what it is shown instead of showing it, for tests and for embedding.
pub struct OffscreenPresenter {
    shared: Arc<Mutex<Record>>,
}

impl OffscreenPresenter {
    /// A presenter, and the record it keeps of what it was shown.
    pub fn new() -> (Self, Arc<Mutex<Record>>) {
        let shared = Arc::new(Mutex::new(Record {
            surfaces: 1,
            ..Record::default()
        }));

        (
            Self {
                shared: shared.clone(),
            },
            shared,
        )
    }
}

impl Presenter for OffscreenPresenter {
    fn show(&mut self, context: &GpuContext, image: &Target, damage: &[PixelRect]) -> Shown {
        let mut record = self.shared.lock().unwrap_or_else(|e| e.into_inner());

        if record.lose_surface {
            record.lose_surface = false;
            record.surfaces += 1;

            return Shown::Skipped;
        }

        if record
            .skip_before_generation
            .is_some_and(|generation| context.generation() < generation)
        {
            return Shown::Skipped;
        }

        if record.skip_next {
            record.skip_next = false;

            return Shown::Skipped;
        }

        // Waits for the GPU: this is for tests, which look at the pixels.
        record.pixels = image.read_pixels(context);
        record.size = (image.width, image.height);
        record.damage = damage.to_vec();
        record.count += 1;

        let delay = record.show_delay;

        drop(record);

        if !delay.is_zero() {
            std::thread::sleep(delay);
        }

        Shown::Presented
    }

    fn surfaces_made(&self) -> u64 {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .surfaces
    }

    fn take_reconfigured(&mut self) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reconfigure_always
    }
}
