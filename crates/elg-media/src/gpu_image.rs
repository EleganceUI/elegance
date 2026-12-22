//! Frames that a producer made in GPU memory, which an app hands over to be shown without a copy
//! through the CPU.
//!
//! A [`GpuImage`] is made on the UI thread and shown by a view. What publishes into it is a
//! [`GpuImageSender`], which goes to any thread. Each frame carries a release, which the producer
//! hears exactly once after the frame was accepted, when nothing shows or keeps the frame any more.

use crate::remote::{Remote, RemoteSetter};
use elg_geometry::Size;
use elg_reactive::State;
use elg_render::display::{
    ArmedFrame, FrameSlot, FrameSource, GpuImageError, GpuImageFormat, GpuImageOrigin,
    ImportRequest, NativeFrame, ReleaseDelivery, ReleaseFn, importer,
};
use std::sync::{Arc, Mutex};

/// What a producer hands over for one frame.
pub struct GpuImageFrame {
    pub format: GpuImageFormat,
    pub width: u32,
    pub height: u32,
    /// The memory, as the platform of the producer says what it is.
    pub native: Box<dyn NativeFrame>,
    /// Comes back in the release, to know which frame it is of.
    pub token: u64,
    /// Called once, from any thread, after the frame was accepted and nothing shows or keeps it any
    /// more; possibly before the call that handed the frame over returns. A frame that was not
    /// accepted is given back instead, and its release is never called. It must not block or call
    /// into the library.
    pub release: ReleaseFn,
}

impl std::fmt::Debug for GpuImageFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuImageFrame")
            .field("format", &self.format)
            .field("size", &(self.width, self.height))
            .field("token", &self.token)
            .finish()
    }
}

/// A picture that a producer fills from any thread with frames in GPU memory: what a GPU image
/// view shows. Make it on the UI thread.
#[derive(Clone)]
pub struct GpuImage {
    ui: std::rc::Rc<ImageUi>,
}

struct ImageUi {
    slot: Arc<FrameSlot>,
    size: Remote<Size>,
    origin: GpuImageOrigin,
    sender: GpuImageSender,
}

/// The size that the UI thread is to be told, and whether a task to tell it is on its way.
struct Latest {
    size: Size,
    posted: bool,
}

struct Shared {
    slot: Arc<FrameSlot>,
    latest: Arc<Mutex<Latest>>,
    /// What the task that tells the UI thread reads when it runs; it holds only a weak reference.
    reader: Arc<dyn Fn() -> Size + Send + Sync>,
    size: RemoteSetter<Size>,
}

impl GpuImage {
    /// A picture that shows `width` by `height` pixels' room until the first frame, with the first
    /// row of its frames at `origin`. A size with no area is an error.
    pub fn new(width: u32, height: u32, origin: GpuImageOrigin) -> Result<Self, GpuImageError> {
        if width == 0 || height == 0 {
            return Err(GpuImageError::InvalidArgument);
        }

        let first = Size::new(width as f32, height as f32);
        let slot = FrameSlot::new();
        let size = Remote::new(first);
        let latest = Arc::new(Mutex::new(Latest {
            size: first,
            posted: false,
        }));
        let reading = latest.clone();
        let reader: Arc<dyn Fn() -> Size + Send + Sync> = Arc::new(move || {
            let mut latest = reading.lock().unwrap_or_else(|e| e.into_inner());

            latest.posted = false;

            latest.size
        });
        let sender = GpuImageSender {
            shared: Arc::new(Shared {
                slot: slot.clone(),
                latest,
                reader,
                size: size.setter(),
            }),
        };

        Ok(Self {
            ui: std::rc::Rc::new(ImageUi {
                slot,
                size,
                origin,
                sender,
            }),
        })
    }

    /// What publishes frames, which can go to any thread.
    pub fn sender(&self) -> GpuImageSender {
        self.ui.sender.clone()
    }

    /// The size in pixels of the frame, or of the room it was made with before one comes. A read
    /// that effects and computed values depend on.
    pub fn natural_size(&self) -> Size {
        self.ui.size.get()
    }

    /// The size of the picture, as the state a view binds to.
    pub fn size_state(&self) -> State<Size> {
        self.ui.size.state()
    }

    /// Where the first row of the frames is.
    pub fn origin(&self) -> GpuImageOrigin {
        self.ui.origin
    }

    /// What a view draws from.
    pub fn source(&self) -> Arc<dyn FrameSource> {
        self.ui.slot.clone()
    }
}

impl PartialEq for GpuImage {
    fn eq(&self, other: &Self) -> bool {
        self.ui.slot.id() == other.ui.slot.id()
    }
}

impl std::fmt::Debug for GpuImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuImage")
            .field("source", &self.ui.slot.id())
            .field("origin", &self.ui.origin)
            .finish()
    }
}

/// Publishes frames to a [`GpuImage`] from any thread.
#[derive(Clone)]
pub struct GpuImageSender {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for GpuImageSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuImageSender").finish_non_exhaustive()
    }
}

impl GpuImageSender {
    /// Shows `frame` in place of the one before, which is let go of. If the frame cannot be
    /// accepted it is given back with the reason, its release is not called, and what is shown is
    /// as it was. After an accepted frame exactly one release follows.
    ///
    /// What is wrong with the frame is told before anything is imported: a size with no area, or
    /// a payload that is not right, is `InvalidArgument` whether there is a renderer or not.
    pub fn publish(&self, frame: GpuImageFrame) -> Result<(), (GpuImageError, GpuImageFrame)> {
        if frame.width == 0 || frame.height == 0 {
            return Err((GpuImageError::InvalidArgument, frame));
        }

        if let Err(error) = frame.native.validate() {
            return Err((error, frame));
        }

        let Some(importer) = importer() else {
            return Err((GpuImageError::DeviceUnavailable, frame));
        };
        let request = ImportRequest {
            native: frame.native.as_ref(),
            format: frame.format,
            width: frame.width,
            height: frame.height,
        };
        let imported = match importer.import(&request) {
            Ok(imported) => imported,
            Err(error) => return Err((error, frame)),
        };

        // From here the frame is accepted: the release is the producer's to hear, once.
        let GpuImageFrame {
            width,
            height,
            token,
            release,
            ..
        } = frame;
        let armed = ArmedFrame::new(imported, ReleaseDelivery::new(token, release));

        // The size is said in the order the frames were shown in, so that two threads cannot leave
        // the size of the one before beside the frame of the one after.
        let before = {
            let mut latest = self.shared.latest.lock().unwrap_or_else(|e| e.into_inner());
            let before = self.shared.slot.push_external(armed, width, height);

            self.tell_ui(&mut latest, Size::new(width as f32, height as f32));

            before
        };

        // The frame that was replaced is released when no lock of ours is held.
        drop(before);

        Ok(())
    }

    /// Shows nothing but black until the next frame, and lets go of the frame that was shown. The
    /// size stays what it was.
    pub fn clear(&self) {
        self.shared.slot.clear();
    }

    /// Says the size to the UI thread: one task, to read the last of what was said, however many
    /// frames came before it ran.
    fn tell_ui(&self, latest: &mut Latest, size: Size) {
        if latest.size == size {
            return;
        }

        latest.size = size;

        if !latest.posted {
            latest.posted = true;

            // A task that is dropped unrun, as at the end of a run, leaves room for another.
            let waiting = self.shared.latest.clone();

            self.shared
                .size
                .set_latest(Arc::downgrade(&self.shared.reader), move || {
                    waiting.lock().unwrap_or_else(|e| e.into_inner()).posted = false;
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_core::ui_tasks::run_ui_tasks;
    use elg_render::display::{
        ExternalFrame, ExternalImporter, GpuImageRelease, ReleaseStatus, set_importer,
    };
    use std::any::Any;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// What the fake importer does, and what the producers were told.
    #[derive(Default)]
    struct Told {
        imports: AtomicUsize,
        released: Mutex<Vec<(ReleaseStatus, u64)>>,
    }

    impl Told {
        fn released(&self) -> Vec<(ReleaseStatus, u64)> {
            self.released.lock().unwrap().clone()
        }
    }

    #[derive(Debug)]
    struct Payload {
        valid: bool,
    }

    impl NativeFrame for Payload {
        fn validate(&self) -> Result<(), GpuImageError> {
            if self.valid {
                Ok(())
            } else {
                Err(GpuImageError::InvalidArgument)
            }
        }

        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    #[derive(Debug)]
    struct Imported;

    impl ExternalFrame for Imported {
        fn as_any(&self) -> &dyn Any {
            self
        }

        fn retire(self: Box<Self>, release: ReleaseDelivery) {
            release.deliver(ReleaseStatus::Ok, None);
        }
    }

    struct Fake {
        told: Arc<Told>,
        fails: Option<GpuImageError>,
    }

    impl ExternalImporter for Fake {
        fn import(&self, _: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
            self.told.imports.fetch_add(1, Ordering::SeqCst);

            match self.fails {
                Some(error) => Err(error),
                None => Ok(Box::new(Imported)),
            }
        }
    }

    /// Runs `test` with a fake importer set, one test at a time, and takes it away after.
    fn with_importer(fails: Option<GpuImageError>, test: impl FnOnce(&Arc<Told>)) {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let told = Arc::new(Told::default());

        // Nothing is waiting from earlier.
        run_ui_tasks();
        set_importer(Some(Arc::new(Fake {
            told: told.clone(),
            fails,
        })));

        test(&told);

        set_importer(None);
        run_ui_tasks();
    }

    fn frame(told: &Arc<Told>, width: u32, height: u32, token: u64, valid: bool) -> GpuImageFrame {
        let told = told.clone();

        GpuImageFrame {
            format: GpuImageFormat::Rgba8,
            width,
            height,
            native: Box::new(Payload { valid }),
            token,
            release: Box::new(move |release: &GpuImageRelease<'_>| {
                told.released
                    .lock()
                    .unwrap()
                    .push((release.status, release.token));
            }),
        }
    }

    fn image() -> (GpuImage, GpuImageSender) {
        let image = GpuImage::new(16, 16, GpuImageOrigin::TopLeft).unwrap();
        let sender = image.sender();

        (image, sender)
    }

    #[test]
    fn a_frame_that_is_replaced_cleared_or_left_with_its_image_is_released_once() {
        with_importer(None, |told| {
            let (image, sender) = image();

            sender.publish(frame(told, 32, 24, 1, true)).unwrap();

            // Showing, so not released.
            assert!(told.released().is_empty());

            sender.publish(frame(told, 32, 24, 2, true)).unwrap();

            assert_eq!(told.released(), [(ReleaseStatus::Ok, 1)]);

            sender.clear();

            assert_eq!(
                told.released(),
                [(ReleaseStatus::Ok, 1), (ReleaseStatus::Ok, 2)]
            );

            sender.publish(frame(told, 32, 24, 3, true)).unwrap();
            drop(image);
            drop(sender);

            assert_eq!(told.released().len(), 3);
            assert_eq!(told.released()[2], (ReleaseStatus::Ok, 3));
        });
    }

    #[test]
    fn a_frame_that_is_not_accepted_comes_back_and_nothing_is_released_or_changed() {
        with_importer(None, |told| {
            let (image, sender) = image();

            sender.publish(frame(told, 32, 24, 1, true)).unwrap();
            run_ui_tasks();

            let id = image.source().version();
            let refused = [
                frame(told, 0, 24, 2, true),
                frame(told, 32, 0, 3, true),
                frame(told, 32, 24, 4, false),
            ];

            for refused in refused {
                let token = refused.token;
                let (error, back) = sender.publish(refused).unwrap_err();

                assert_eq!(error, GpuImageError::InvalidArgument);
                assert_eq!(back.token, token);

                // Dropping what came back calls nothing.
                drop(back);
            }

            assert!(told.released().is_empty());
            assert_eq!(image.source().version(), id);

            // What is shown and its size are as they were.
            assert_eq!(image.natural_size(), Size::new(32.0, 24.0));
        });
    }

    #[test]
    fn what_the_importer_refuses_or_the_lack_of_one_gives_the_frame_back_with_the_reason() {
        for error in [
            GpuImageError::Unsupported,
            GpuImageError::ImportFailed,
            GpuImageError::DeviceUnavailable,
        ] {
            with_importer(Some(error), |told| {
                let (_image, sender) = image();
                let (reason, back) = sender.publish(frame(told, 8, 8, 5, true)).unwrap_err();

                assert_eq!(reason, error);
                assert_eq!(told.imports.load(Ordering::SeqCst), 1);

                drop(back);

                assert!(told.released().is_empty());
            });
        }

        // No renderer at all.
        with_importer(None, |told| {
            set_importer(None);

            let (_image, sender) = image();
            let (reason, _) = sender.publish(frame(told, 8, 8, 5, true)).unwrap_err();

            assert_eq!(reason, GpuImageError::DeviceUnavailable);
            assert_eq!(told.imports.load(Ordering::SeqCst), 0);
        });
    }

    #[test]
    fn a_frame_with_something_wrong_is_invalid_whether_there_is_a_renderer_or_not() {
        with_importer(None, |told| {
            set_importer(None);

            let (_image, sender) = image();
            let (reason, _) = sender.publish(frame(told, 8, 8, 5, false)).unwrap_err();

            assert_eq!(reason, GpuImageError::InvalidArgument);
        });
    }

    #[test]
    fn an_image_has_a_size_a_stable_source_and_keeps_its_size_when_it_is_cleared() {
        with_importer(None, |told| {
            assert_eq!(
                GpuImage::new(0, 4, GpuImageOrigin::TopLeft).unwrap_err(),
                GpuImageError::InvalidArgument
            );
            assert!(GpuImage::new(4, 0, GpuImageOrigin::TopLeft).is_err());

            let (image, sender) = image();
            let source = image.source().id();

            assert_eq!(image.natural_size(), Size::new(16.0, 16.0));
            assert_eq!(image.source().id(), source);
            assert_eq!(image.origin(), GpuImageOrigin::TopLeft);

            sender.publish(frame(told, 32, 24, 1, true)).unwrap();
            run_ui_tasks();
            sender.clear();
            run_ui_tasks();

            assert_eq!(image.natural_size(), Size::new(32.0, 24.0));
            assert_eq!(image.source().id(), source);
        });
    }

    #[test]
    fn frames_that_change_size_in_a_burst_post_one_task_and_release_the_ones_between() {
        with_importer(None, |told| {
            let (image, sender) = image();
            let posted = Arc::new(AtomicUsize::new(0));
            let counted = posted.clone();

            // The waker is called by every thread that posts a task, and threads that are not
            // this test's post them too (the ticker thread of the audio players sets values through
            // the same queue, and takes no lock of the tests): only the posts of the threads that
            // publish here are counted.
            let publishers = Arc::new(Mutex::new(Vec::new()));
            let known = publishers.clone();

            elg_core::ui_tasks::set_ui_task_waker(Some(Arc::new(move || {
                let me = std::thread::current().id();

                if known
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains(&me)
                {
                    counted.fetch_add(1, Ordering::SeqCst);
                }
            })));

            for (token, (width, height)) in [(32, 24), (48, 40), (64, 48)].into_iter().enumerate() {
                let sender = sender.clone();
                let told = told.clone();
                let publishers = publishers.clone();

                std::thread::spawn(move || {
                    publishers
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(std::thread::current().id());

                    sender
                        .publish(frame(&told, width, height, token as u64 + 1, true))
                        .unwrap();
                })
                .join()
                .unwrap();
            }

            elg_core::ui_tasks::set_ui_task_waker(None);

            // One task for the burst, and the two frames that were replaced were released with
            // no task run.
            assert_eq!(posted.load(Ordering::SeqCst), 1);
            assert_eq!(
                told.released(),
                [(ReleaseStatus::Ok, 1), (ReleaseStatus::Ok, 2)]
            );

            // It says the last size.
            assert!(run_ui_tasks());
            assert_eq!(image.natural_size(), Size::new(64.0, 48.0));
            assert!(!run_ui_tasks());
        });
    }

    #[test]
    fn a_task_that_was_dropped_unrun_leaves_room_for_the_next_one() {
        with_importer(None, |told| {
            let (image, sender) = image();

            sender.publish(frame(told, 32, 24, 1, true)).unwrap();

            // The run ends, and the task that was to tell the size goes with it.
            elg_core::ui_tasks::end_ui_tasks();

            assert!(!run_ui_tasks());

            sender.publish(frame(told, 48, 40, 2, true)).unwrap();

            assert!(run_ui_tasks());
            assert_eq!(image.natural_size(), Size::new(48.0, 40.0));
        });
    }

    #[test]
    fn frames_published_by_threads_leave_the_size_of_the_frame_that_is_shown() {
        with_importer(None, |told| {
            let (image, sender) = image();

            std::thread::scope(|scope| {
                for token in 0..8_u64 {
                    let (sender, told) = (sender.clone(), told.clone());

                    scope.spawn(move || {
                        let side = 8 * (token as u32 + 1);

                        sender
                            .publish(frame(&told, side, side, token, true))
                            .unwrap();
                    });
                }
            });

            run_ui_tasks();

            // Whichever frame won, the size is the size of the frame that is shown: the one that
            // was not released.
            let released: Vec<u64> = told.released().iter().map(|(_, token)| *token).collect();
            let shown = (0..8_u64).find(|token| !released.contains(token)).unwrap();

            assert_eq!(
                image.natural_size(),
                Size::new(8.0 * (shown as f32 + 1.0), 8.0 * (shown as f32 + 1.0))
            );
        });
    }

    #[test]
    fn a_task_that_is_waiting_keeps_neither_the_image_nor_the_last_frame_alive() {
        with_importer(None, |told| {
            let (image, sender) = image();

            sender.publish(frame(told, 32, 24, 1, true)).unwrap();

            // The task is posted and has not run: the frame still goes with the image.
            drop(image);
            drop(sender);

            assert_eq!(told.released(), [(ReleaseStatus::Ok, 1)]);

            run_ui_tasks();
        });
    }
}
