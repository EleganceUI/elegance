//! Frames that a producer made in GPU memory, which the renderer shows without copying them through
//! the CPU: what the producer hands over, the importer that turns it into something the renderer
//! can draw, and the one release that tells the producer it may use its memory again.
//!
//! This is the part that has no operating system or graphics API in it. A payload for a platform
//! (a file descriptor of Vulkan memory, an IOSurface) and the importer for it are in `elg-platform`.

use std::any::Any;
use std::fmt::Debug;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

/// How the pixels of an image in GPU memory are laid out: 8 bits to each channel, normalised, with
/// straight alpha. The colour is read as sRGB.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GpuImageFormat {
    Rgba8,
    Bgra8,
}

/// Which corner the first row of an image is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GpuImageOrigin {
    TopLeft,
    BottomLeft,
}

/// Why a frame was not accepted. The frame is given back with it, and no release follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuImageError {
    /// A size, a format or a field of the payload that cannot be right.
    InvalidArgument,
    /// There is no renderer yet, or its device is not there.
    DeviceUnavailable,
    /// The renderer cannot import what the payload is, as one that draws with another API.
    Unsupported,
    /// The graphics driver refused what was handed over.
    ImportFailed,
}

/// What a release says of how the frame was used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseStatus {
    /// The renderer will submit no more work that reads the frame, and the payload says what the
    /// producer waits for before it writes again.
    Ok,
    /// What the producer was told to wait for could not be made, or the device was lost: the
    /// producer should not trust the memory to be in the state it left it in.
    SyncFailed,
    InternalError,
}

/// The release of a frame: the one call that gives the memory back to its producer.
#[derive(Debug)]
pub struct GpuImageRelease<'a> {
    pub status: ReleaseStatus,
    /// The number the producer gave the frame, to know which frame this is of.
    pub token: u64,
    /// What a platform adds: a file descriptor to wait on, and the layout the memory is left in.
    pub native: Option<&'a dyn Any>,
}

/// What the producer gives to hear that a frame is not used any more. It runs on any thread, may
/// run before the call that handed the frame over returns, and must not block or call back into
/// the library.
pub type ReleaseFn = Box<dyn FnOnce(&GpuImageRelease<'_>) + Send + 'static>;

/// The right to call the release of one frame, once. A delivery that is dropped without being used
/// tells the producer that synchronization failed, so that the release is called even when the
/// thread that was to call it is gone.
pub struct ReleaseDelivery {
    token: u64,
    callback: Option<ReleaseFn>,
}

impl ReleaseDelivery {
    pub fn new(token: u64, callback: ReleaseFn) -> Self {
        Self {
            token,
            callback: Some(callback),
        }
    }

    /// Calls the release with `status` and what the platform adds. What the callback throws is let
    /// go of: a producer's fault does not end the thread that releases.
    pub fn deliver(mut self, status: ReleaseStatus, native: Option<&dyn Any>) {
        self.call(status, native);
    }

    fn call(&mut self, status: ReleaseStatus, native: Option<&dyn Any>) {
        let Some(callback) = self.callback.take() else {
            return;
        };
        let release = GpuImageRelease {
            status,
            token: self.token,
            native,
        };

        let _ = catch_unwind(AssertUnwindSafe(|| callback(&release)));
    }
}

impl Drop for ReleaseDelivery {
    fn drop(&mut self) {
        self.call(ReleaseStatus::SyncFailed, None);
    }
}

impl Debug for ReleaseDelivery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReleaseDelivery")
            .field("token", &self.token)
            .field("pending", &self.callback.is_some())
            .finish()
    }
}

/// What a platform hands over for one frame, as plain data that can be checked without a renderer.
pub trait NativeFrame: Any + Send + Debug {
    /// Whether the fields can be right: sizes, flags, handles that are not negative.
    fn validate(&self) -> Result<(), GpuImageError>;

    fn as_any(&self) -> &dyn Any;
}

/// What an importer is asked to import.
pub struct ImportRequest<'a> {
    pub native: &'a dyn NativeFrame,
    pub format: GpuImageFormat,
    pub width: u32,
    pub height: u32,
}

/// What an importer made of a frame: what the renderer draws, and what ends the frame.
pub trait ExternalFrame: Send + Sync + Debug {
    /// The importer's own frame, for the renderer that made the importer to use.
    fn as_any(&self) -> &dyn Any;

    /// The frame is not shown any more, and no more work will read it: gives the memory back. Runs
    /// on whichever thread let go of the last reference to the frame, so it only hands the work to
    /// a thread of its own, and does not block.
    fn retire(self: Box<Self>, release: ReleaseDelivery);
}

/// Imports frames. Called on any thread.
pub trait ExternalImporter: Send + Sync {
    fn import(&self, request: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError>;
}

static IMPORTER: Mutex<Option<Arc<dyn ExternalImporter>>> = Mutex::new(None);

/// Sets the importer of the process: the one that the renderer in use made, or none.
pub fn set_importer(importer: Option<Arc<dyn ExternalImporter>>) {
    *IMPORTER.lock().unwrap_or_else(|e| e.into_inner()) = importer;
}

/// The importer of the process, if there is one.
pub fn importer() -> Option<Arc<dyn ExternalImporter>> {
    IMPORTER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A frame that was accepted: it lives as long as anything draws or holds it, and when the last
/// reference goes the release is delivered, once, wherever that is.
pub struct ArmedFrame {
    frame: Option<Box<dyn ExternalFrame>>,
    /// In a lock only so that a frame can be shared between threads: it is used once, as the last
    /// reference goes.
    release: Mutex<Option<ReleaseDelivery>>,
}

impl ArmedFrame {
    pub fn new(frame: Box<dyn ExternalFrame>, release: ReleaseDelivery) -> Arc<Self> {
        Arc::new(Self {
            frame: Some(frame),
            release: Mutex::new(Some(release)),
        })
    }

    /// What the importer made of the frame.
    pub fn frame(&self) -> &dyn ExternalFrame {
        self.frame.as_deref().expect("a frame until it is retired")
    }
}

impl Drop for ArmedFrame {
    fn drop(&mut self) {
        let release = self.release.get_mut().unwrap_or_else(|e| e.into_inner());

        if let (Some(frame), Some(release)) = (self.frame.take(), release.take()) {
            frame.retire(release);
        }
    }
}

impl Debug for ArmedFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArmedFrame")
            .field("frame", &self.frame)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// What the fake importer saw, and what the producer was told.
    #[derive(Default)]
    struct Seen {
        retired: AtomicUsize,
        released: Mutex<Vec<(ReleaseStatus, u64)>>,
    }

    #[derive(Debug)]
    struct Fake {
        seen: Arc<Seen>,
        /// What the fake does when it is retired.
        how: Retire,
    }

    #[derive(Debug, Clone, Copy)]
    enum Retire {
        Deliver,
        Forget,
    }

    impl Debug for Seen {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Seen")
        }
    }

    impl ExternalFrame for Fake {
        fn as_any(&self) -> &dyn Any {
            self
        }

        fn retire(self: Box<Self>, release: ReleaseDelivery) {
            self.seen.retired.fetch_add(1, Ordering::SeqCst);

            match self.how {
                Retire::Deliver => release.deliver(ReleaseStatus::Ok, None),
                Retire::Forget => drop(release),
            }
        }
    }

    fn armed(seen: &Arc<Seen>, how: Retire, token: u64) -> Arc<ArmedFrame> {
        let told = seen.clone();
        let delivery = ReleaseDelivery::new(
            token,
            Box::new(move |release| {
                told.released
                    .lock()
                    .unwrap()
                    .push((release.status, release.token));
            }),
        );

        ArmedFrame::new(
            Box::new(Fake {
                seen: seen.clone(),
                how,
            }),
            delivery,
        )
    }

    #[test]
    fn the_release_comes_once_when_the_last_reference_goes_and_not_before() {
        let seen = Arc::new(Seen::default());
        let frame = armed(&seen, Retire::Deliver, 7);
        let copy = frame.clone();

        drop(frame);

        assert_eq!(seen.retired.load(Ordering::SeqCst), 0);
        assert!(seen.released.lock().unwrap().is_empty());

        drop(copy);

        assert_eq!(seen.retired.load(Ordering::SeqCst), 1);
        assert_eq!(*seen.released.lock().unwrap(), [(ReleaseStatus::Ok, 7)]);
    }

    #[test]
    fn a_delivery_that_is_dropped_unused_tells_the_producer_that_synchronization_failed_once() {
        let seen = Arc::new(Seen::default());

        drop(armed(&seen, Retire::Forget, 3));

        assert_eq!(
            *seen.released.lock().unwrap(),
            [(ReleaseStatus::SyncFailed, 3)]
        );
    }

    #[test]
    fn a_release_that_panics_is_let_go_of_and_never_called_twice() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let delivery = ReleaseDelivery::new(
            1,
            Box::new(move |_| {
                counted.fetch_add(1, Ordering::SeqCst);

                panic!("the producer's release");
            }),
        );

        delivery.deliver(ReleaseStatus::Ok, None);

        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_release_is_delivered_from_the_thread_that_lets_go_of_the_frame() {
        let seen = Arc::new(Seen::default());
        let frame = armed(&seen, Retire::Deliver, 9);

        std::thread::spawn(move || drop(frame)).join().unwrap();

        assert_eq!(*seen.released.lock().unwrap(), [(ReleaseStatus::Ok, 9)]);
    }

    #[test]
    fn the_importer_of_the_process_is_set_and_taken_away() {
        struct None_;

        impl ExternalImporter for None_ {
            fn import(
                &self,
                _: &ImportRequest<'_>,
            ) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
                Err(GpuImageError::Unsupported)
            }
        }

        set_importer(Some(Arc::new(None_)));

        assert!(importer().is_some());

        set_importer(None);

        assert!(importer().is_none());
    }
}
