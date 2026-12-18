//! What happens to a frame when the renderer is done with it.
//!
//! The release of a frame must not block, so the callback only hands the frame over: a frame given
//! back with `Ok` goes to the graveyard, which the producer's own calls empty (that is where its
//! memory is freed); any other status says the renderer may still read it, and the frame is
//! quarantined.

use super::budget::Permit;
use crate::backend::SharedImage;
use elegance::{GpuImageRelease, ReleaseFn, ReleaseStatus};
use std::sync::{Arc, Mutex};

/// A frame that the renderer is done with, and the slot it held.
struct Retired {
    _image: Box<dyn SharedImage>,
    _permit: Permit,
}

/// The frames to free. The slot of each is given back when it is freed.
#[derive(Default)]
pub(crate) struct Graveyard(Mutex<Vec<Retired>>);

impl Graveyard {
    /// Frees what was given back. The frames are dropped outside the lock.
    pub fn empty(&self) {
        let dead = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));

        drop(dead);
    }

    fn bury(&self, retired: Retired) {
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

        Some(Retired {
            _image: image,
            _permit: permit,
        })
    }
}

/// The release that a published frame carries: exactly one call follows an accepted frame.
pub(crate) fn release_of(held: Arc<Held>, graveyard: Arc<Graveyard>) -> ReleaseFn {
    Box::new(move |release: &GpuImageRelease<'_>| {
        let Some(retired) = held.take() else {
            return;
        };

        if release.status == ReleaseStatus::Ok {
            graveyard.bury(retired);
        } else {
            // The renderer may still read the memory: it is neither freed nor is its slot given
            // back.
            let Retired { _image, _permit } = retired;

            std::mem::forget(_image);
            _permit.quarantine();
        }
    })
}
