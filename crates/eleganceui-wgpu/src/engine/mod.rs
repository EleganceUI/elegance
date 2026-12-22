//! The core of the bridge: frames in flight, the bound on them, publishing, and what happens when
//! the renderer gives a frame back. It knows no graphics API: everything that touches one is a
//! [`Producer`] and the images it makes.

mod budget;
mod release;

use crate::backend::{Encode, Producer};
use crate::{Config, Error};
use budget::{Counts, Permit};
use eleganceui::{GpuImage, GpuImageError, GpuImageFrame, GpuImageSender};
use release::{Held, Ring, release_of};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub(crate) struct Engine {
    producer: Box<dyn Producer>,
    config: Config,
    sender: GpuImageSender,
    counts: Arc<Counts>,
    ring: Arc<Ring>,
    /// Whether frames given back are used again. Always, except where the cost of making each is
    /// measured.
    recycle: bool,
    token: u64,
}

impl Engine {
    /// The engine for `producer`, and the image that its frames are shown in: made here, on the
    /// calling thread (the UI thread), and not carried by the engine, which may move to another.
    pub fn new(producer: Box<dyn Producer>, config: Config) -> Result<(Self, GpuImage), Error> {
        config.validate()?;

        if !config.fits(producer.max_dimension()) {
            return Err(Error::InvalidConfig);
        }

        let image =
            GpuImage::new(config.width, config.height, config.origin).map_err(Error::Publish)?;
        let engine = Self {
            producer,
            config,
            sender: image.sender(),
            counts: Arc::default(),
            ring: Arc::default(),
            recycle: true,
            token: 0,
        };

        Ok((engine, image))
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Sets the size of the frames from now on. Frames that are in use keep theirs, those that wait
    /// to be used again are freed (they would not fit), and the budget is the same. A size of zero,
    /// or one the device does not make, leaves the size as it was.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        let next = Config {
            width,
            height,
            ..self.config
        };

        if width == 0 || height == 0 || !next.fits(self.producer.max_dimension()) {
            return Err(Error::InvalidConfig);
        }

        self.config = next;
        self.ring.empty();

        Ok(())
    }

    /// The frames in use: being made, shown, or still read by the renderer. Those that wait in the
    /// ring to be drawn into again are not counted, though they hold their slots.
    pub fn in_flight(&self) -> usize {
        self.counts
            .active
            .load(Ordering::Acquire)
            .saturating_sub(self.ring.len())
    }

    /// Chooses whether frames given back are drawn into again (the default) or freed, so that the
    /// cost of making each can be measured.
    pub fn set_recycling(&mut self, on: bool) {
        self.recycle = on;

        if !on {
            self.ring.empty();
        }
    }

    pub fn quarantined(&self) -> usize {
        self.counts.quarantined.load(Ordering::Acquire)
    }

    /// Makes a frame, has `encode` draw into it, and publishes it.
    ///
    /// A frame that the renderer gave back is drawn into again; where there is none, a new one is
    /// made, and without a slot for it that is `Busy`. A frame the renderer does not accept is freed
    /// and the slot is free again; one it accepts is held until its release.
    pub fn render(&mut self, encode: &mut Encode<'_>) -> Result<(), Error> {
        if !self.recycle {
            self.ring.empty();
        }

        let (mut image, permit) = match self.ring.take(&self.config) {
            Some(recycled) => recycled,
            None => {
                let permit = Permit::new(&self.counts, self.config.max_frames)?;

                (self.producer.create(&self.config)?, permit)
            }
        };
        let gpu_wait = image.submit(encode)?;

        if !gpu_wait {
            image.wait()?;
        }

        let held = Held::new(image, permit);

        self.publish(&held, gpu_wait)
    }

    /// Hands the frame to the renderer. A renderer that cannot wait for the signal of the GPU is
    /// asked again for a frame that is finished.
    fn publish(&mut self, held: &Arc<Held>, mut gpu_wait: bool) -> Result<(), Error> {
        loop {
            self.token += 1;

            let native = held.with(|image| image.payload(gpu_wait));
            let Some(native) = native else {
                return Err(Error::Device("the frame is gone".into()));
            };
            let frame = GpuImageFrame {
                format: self.config.frame_format(),
                width: self.config.width,
                height: self.config.height,
                native,
                token: self.token,
                release: release_of(held.clone(), Arc::downgrade(&self.ring)),
            };

            match self.sender.publish(frame) {
                Ok(()) => return Ok(()),
                Err((GpuImageError::Unsupported, _)) if gpu_wait => {
                    held.with(|image| image.wait()).transpose()?;
                    gpu_wait = false;
                }
                Err((error, _)) => {
                    // The frame is ours again: waited for where the GPU may still write it, and freed.
                    if gpu_wait {
                        let _ = held.with(|image| image.wait());
                    }

                    drop(held.take_back());

                    return Err(Error::Publish(error));
                }
            }
        }
    }

    /// Shows nothing until the next frame, and lets go of the frame that is shown.
    pub fn clear(&self) {
        self.sender.clear();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.ring.empty();
    }
}

#[cfg(test)]
mod tests;
