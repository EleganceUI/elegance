//! How the render thread shows a window's image, and a stand-in that shows it nowhere.

use crate::display::PixelRect;
use crate::gpu::{GpuContext, HeldImage, SharedBlit, Shown, SurfacePresenter, Target};
use std::sync::{Arc, Mutex};

/// Shows the image of one window. The render thread owns it, and so every GPU object it holds.
pub trait Presenter: Send {
    /// Shows `image`, the window's whole image. `damage` is the part that changed since the last
    /// image shown, as a hint; empty for all of it.
    fn show(&mut self, context: &GpuContext, image: &Target, damage: &[PixelRect]) -> Shown;

    /// How many surfaces have been made. A new surface shows nothing of what the window showed.
    fn surfaces_made(&self) -> u64;

    /// A surface that a device chosen after a loss must be able to present to, if there is one.
    fn compatible_surface(&self) -> Option<&wgpu::Surface<'static>> {
        None
    }

    /// What fills the part of the window's surface past its image, where a surface may be larger than the image (see
    /// `SurfacePresenter::surface_size`): the window's background. Nothing to do by default.
    fn set_margin(&mut self, _background: elg_paint::Color) {}

    /// Draws `image` as [`show`](Self::show) does without giving it to the window system: the image comes back to be
    /// presented by the thread of the window. A presenter that cannot hold an image shows it at once, and says so
    /// with `Err`, as it does an image that could not be shown.
    fn hold(
        &mut self,
        context: &GpuContext,
        image: &Target,
        damage: &[PixelRect],
    ) -> Result<HeldImage, Shown> {
        Err(self.show(context, image, damage))
    }

    /// Notes that an image previously returned by [`hold`](Self::hold) was dropped without being
    /// presented, so a swapchain that cannot discard acquired images can reconfigure itself.
    fn discarded_held(&mut self) {}

    /// Shares compiled blit pipelines across windows on the render thread.
    fn share_blit(&mut self, _blit: &SharedBlit) {}
}

impl Presenter for SurfacePresenter {
    fn share_blit(&mut self, blit: &SharedBlit) {
        SurfacePresenter::share_blit(self, blit);
    }
    fn set_margin(&mut self, background: elg_paint::Color) {
        SurfacePresenter::set_margin(self, background);
    }

    fn hold(
        &mut self,
        context: &GpuContext,
        image: &Target,
        damage: &[PixelRect],
    ) -> Result<HeldImage, Shown> {
        SurfacePresenter::hold(self, context, image, damage).ok_or(Shown::Skipped)
    }

    fn discarded_held(&mut self) {
        SurfacePresenter::discarded_held(self);
    }

    fn show(&mut self, context: &GpuContext, image: &Target, damage: &[PixelRect]) -> Shown {
        SurfacePresenter::show(self, context, image, damage)
    }

    fn surfaces_made(&self) -> u64 {
        SurfacePresenter::surfaces_made(self)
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
    /// How many images were held for the thread of the window ([`Presenter::hold`]). One is kept when it is held
    /// (`pixels`) and counted as shown (`count`) when it is presented.
    pub held: u64,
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
    fn hold(
        &mut self,
        context: &GpuContext,
        image: &Target,
        damage: &[PixelRect],
    ) -> Result<HeldImage, Shown> {
        match self.keep(context, image, damage) {
            Shown::Presented => {
                self.shared.lock().unwrap_or_else(|e| e.into_inner()).held += 1;

                let shared = self.shared.clone();

                Ok(HeldImage::new(move || {
                    shared.lock().unwrap_or_else(|e| e.into_inner()).count += 1;
                }))
            }
            skipped => Err(skipped),
        }
    }

    fn show(&mut self, context: &GpuContext, image: &Target, damage: &[PixelRect]) -> Shown {
        let shown = self.keep(context, image, damage);

        if shown == Shown::Presented {
            self.shared.lock().unwrap_or_else(|e| e.into_inner()).count += 1;
        }

        shown
    }

    fn surfaces_made(&self) -> u64 {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .surfaces
    }
}

impl OffscreenPresenter {
    /// Keeps `image` in the record as an image that is shown, without counting it, or says why it is not.
    fn keep(&mut self, context: &GpuContext, image: &Target, damage: &[PixelRect]) -> Shown {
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

        let delay = record.show_delay;

        drop(record);

        if !delay.is_zero() {
            std::thread::sleep(delay);
        }

        Shown::Presented
    }
}
