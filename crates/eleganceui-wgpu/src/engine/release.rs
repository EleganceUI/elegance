//! What happens to a frame when the renderer is done with it.
//!
//! The release of a frame must not block, so the callback only hands the frame over: a frame given
//! back with `Ok` goes to the ring, where it waits to be drawn into again by the producer's next
//! frame (or is freed, when it does not fit any more); any other status says the renderer may still
//! read it, and the frame is quarantined.

use super::budget::Permit;
use crate::Config;
use crate::backend::SharedImage;
use eleganceui::{GpuImageRelease, ReleaseFn, ReleaseStatus};
use std::sync::{Arc, Mutex, Weak};

/// A frame that the renderer is done with, and the slot it held.
struct Retired {
    image: Box<dyn SharedImage>,
    permit: Permit,
}

/// The frames that the renderer gave back, kept to be used again: each holds its slot, so the frames
/// that exist, those here and those in use, never exceed the budget.
#[derive(Default)]
pub(crate) struct Ring(Mutex<Vec<Retired>>);

impl Ring {
    /// A frame ready to be drawn into for `config`, with the slot it holds. Frames that cannot be
    /// are freed on the way (their slots are free again). Looked at from the newest, which is the
    /// one most likely still in the caches of the GPU.
    pub fn take(&self, config: &Config) -> Option<(Box<dyn SharedImage>, Permit)> {
        loop {
            let retired = self.0.lock().unwrap_or_else(|e| e.into_inner()).pop()?;
            let Retired {
                mut image, permit, ..
            } = retired;

            if image.refresh(config) {
                return Some((image, permit));
            }

            // Freed here, outside the lock, with its slot.
            drop((image, permit));
        }
    }

    /// How many frames wait here.
    pub fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Frees every frame that waits. The frames are dropped outside the lock.
    pub fn empty(&self) {
        let dead = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));

        drop(dead);
    }

    fn keep(&self, retired: Retired) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(retired);
    }
}

/// What the release of a frame holds until it is called. The producer keeps a share while it
/// publishes, to take the frame back when the renderer does not accept it.
pub(crate) struct Held(Mutex<Option<(Box<dyn SharedImage>, Permit)>>);

impl Held {
    pub fn new(image: Box<dyn SharedImage>, permit: Permit) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Some((image, permit)))))
    }

    /// Runs `with` on the image, while it is held.
    pub fn with<T>(&self, with: impl FnOnce(&mut dyn SharedImage) -> T) -> Option<T> {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());

        held.as_mut().map(|(image, _)| with(image.as_mut()))
    }

    /// The frame, the permit with it, when the renderer did not take it.
    pub fn take_back(&self) -> Option<(Box<dyn SharedImage>, Permit)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    fn take(&self) -> Option<Retired> {
        let (image, permit) = self.take_back()?;

        Some(Retired { image, permit })
    }
}

/// The release that a published frame carries: exactly one call follows an accepted frame.
pub(crate) fn release_of(held: Arc<Held>, ring: Weak<Ring>) -> ReleaseFn {
    Box::new(move |release: &GpuImageRelease<'_>| {
        let Some(retired) = held.take() else {
            return;
        };

        if release.status == ReleaseStatus::Ok {
            if let Some(ring) = ring.upgrade() {
                ring.keep(retired);
            }
        } else {
            // The renderer may still read the memory: it is neither freed nor is its slot given
            // back.
            let Retired { image, permit } = retired;

            std::mem::forget(image);
            permit.quarantine();
        }
    })
}
