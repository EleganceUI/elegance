//! A camera's live picture.

use crate::backend::{
    CameraEngine, CameraRequest, EngineHost, MediaBackend, NO_CAMERAS, media_backend,
};
use crate::feed::VideoFeed;
use crate::remote::Remote;
use elg_geometry::Size;
use std::cell::RefCell;
use std::sync::Arc;

/// How a camera is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraOptions {
    /// Empty for the first camera.
    pub device_id: String,
    /// The width in pixels that is preferred; the camera's closest mode is used.
    pub width: u32,
    /// The height in pixels that is preferred; the camera's closest mode is used.
    pub height: u32,
    /// Whether a preview shows a mirror image, as people expect of themselves.
    pub mirrored: bool,
}

impl Default for CameraOptions {
    fn default() -> Self {
        Self {
            device_id: String::new(),
            width: 1280,
            height: 720,
            mirrored: true,
        }
    }
}

/// A camera's live picture. Copies share the camera, which stops when the last copy and the last
/// view that shows it are gone. Making one does not start capturing: `start` does. Make it on the UI
/// thread.
#[derive(Clone)]
pub struct Camera {
    inner: std::rc::Rc<CameraInner>,
}

struct CameraInner {
    feed: VideoFeed,
    engine: RefCell<Option<Box<dyn CameraEngine>>>,
    running: Remote<bool>,
    error: Remote<String>,
    mirrored: bool,
}

impl Camera {
    /// A camera of the system's backend. Without one, the camera says so in `error`.
    pub fn new(options: CameraOptions) -> Self {
        match media_backend() {
            Some(backend) => Self::with_backend(&backend, options),
            None => Self::unavailable(options, NO_CAMERAS),
        }
    }

    /// A camera of `backend`, which is what tests give.
    pub fn with_backend(backend: &Arc<dyn MediaBackend>, options: CameraOptions) -> Self {
        let camera = Self::unavailable(options.clone(), "");
        let inner = &camera.inner;
        let host = EngineHost {
            frames: inner.feed.sender(),
            playing: inner.running.setter(),
            error: inner.error.setter(),
            ready: None,
            duration: None,
        };
        let request = CameraRequest {
            device_id: options.device_id,
            width: options.width,
            height: options.height,
        };

        match backend.open_camera(&request, host) {
            Ok(engine) => *inner.engine.borrow_mut() = Some(engine),
            Err(message) => inner.error.set(message),
        }

        camera
    }

    fn unavailable(options: CameraOptions, error: &str) -> Self {
        Self {
            inner: std::rc::Rc::new(CameraInner {
                feed: VideoFeed::new(),
                engine: RefCell::new(None),
                running: Remote::new(false),
                error: Remote::new(error.to_owned()),
                mirrored: options.mirrored,
            }),
        }
    }

    /// Starts capturing. A failure (no camera, no access) is in [`error`](Self::error).
    pub fn start(&self) {
        if self.inner.engine.borrow().is_none() || self.inner.running.peek() {
            return;
        }

        self.inner.error.set(String::new());
        self.inner.running.set(true);

        if let Some(engine) = self.inner.engine.borrow_mut().as_mut() {
            engine.start();
        }
    }

    /// Stops capturing. The last picture stays.
    pub fn stop(&self) {
        if let Some(engine) = self.inner.engine.borrow_mut().as_mut() {
            engine.stop();
        }

        self.inner.running.set(false);
    }

    /// Whether it is capturing. A read that effects and computed values depend on.
    pub fn is_running(&self) -> bool {
        self.inner.running.get()
    }

    /// The pixels of the frames, zero until the first one. A tracked read.
    pub fn size(&self) -> Size {
        self.inner.feed.size()
    }

    /// Why it cannot capture, or an empty text. A tracked read.
    pub fn error(&self) -> String {
        self.inner.error.get()
    }

    /// Whether a preview of it shows a mirror image.
    pub fn mirrored(&self) -> bool {
        self.inner.mirrored
    }

    /// The newest frame as a PNG file, not mirrored, or none before the first frame.
    pub fn snapshot(&self) -> Option<Vec<u8>> {
        let frame = self.inner.feed.source().frame()?;
        let bgra = crate::convert::frame_to_bgra(&frame)?;

        crate::convert::encode_png(&bgra, frame.width, frame.height)
    }

    /// Where its frames are, for the view that shows it.
    pub fn feed(&self) -> &VideoFeed {
        &self.inner.feed
    }
}

impl Drop for CameraInner {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.get_mut() {
            engine.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::CameraDevice;
    use elg_core::ui_tasks::run_ui_tasks;
    use elg_render::display::PixelFormat;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread::JoinHandle;

    /// What a fake camera shows the test.
    #[derive(Default)]
    struct Seen {
        started: AtomicUsize,
        stopped: AtomicUsize,
        request: std::sync::Mutex<Option<CameraRequest>>,
    }

    struct Fake {
        seen: Arc<Seen>,
        host: EngineHost,
        /// What the capture thread does when it is started.
        fail: bool,
        thread: Option<JoinHandle<()>>,
        running: Arc<AtomicBool>,
    }

    impl CameraEngine for Fake {
        fn start(&mut self) {
            self.seen.started.fetch_add(1, Ordering::SeqCst);
            self.running.store(true, Ordering::SeqCst);

            let host = self.host.clone();
            let fail = self.fail;

            self.thread = Some(std::thread::spawn(move || {
                if fail {
                    host.set_error("no camera was found");
                    host.set_playing(false);
                } else {
                    host.frames()
                        .push(PixelFormat::Bgra, 16, 9, vec![0; 16 * 9 * 4], false);
                }
            }));
        }

        fn stop(&mut self) {
            if let Some(thread) = self.thread.take() {
                thread.join().unwrap();
                self.seen.stopped.fetch_add(1, Ordering::SeqCst);
            }

            self.running.store(false, Ordering::SeqCst);
        }
    }

    struct FakeBackend {
        seen: Arc<Seen>,
        fail: bool,
    }

    impl MediaBackend for FakeBackend {
        fn cameras(&self) -> Vec<CameraDevice> {
            vec![CameraDevice {
                id: "/dev/video0".to_owned(),
                name: "Fake".to_owned(),
            }]
        }

        fn open_camera(
            &self,
            request: &CameraRequest,
            host: EngineHost,
        ) -> Result<Box<dyn CameraEngine>, String> {
            *self.seen.request.lock().unwrap() = Some(request.clone());

            Ok(Box::new(Fake {
                seen: self.seen.clone(),
                host,
                fail: self.fail,
                thread: None,
                running: Arc::new(AtomicBool::new(false)),
            }))
        }
    }

    fn backend(fail: bool) -> (Arc<dyn MediaBackend>, Arc<Seen>) {
        let seen = Arc::new(Seen::default());

        (
            Arc::new(FakeBackend {
                seen: seen.clone(),
                fail,
            }),
            seen,
        )
    }

    #[test]
    fn options_prefer_hd_and_a_mirror_image() {
        let options = CameraOptions::default();

        assert_eq!((options.width, options.height), (1280, 720));
        assert!(options.mirrored);
        assert!(options.device_id.is_empty());
    }

    #[test]
    fn without_a_backend_the_camera_says_so_and_starting_does_nothing() {
        let camera = Camera::new(CameraOptions::default());

        camera.start();

        assert_eq!(camera.error(), "cameras aren't available on this system");
        assert!(!camera.is_running());
        assert!(camera.mirrored());
        assert!(crate::backend::camera_devices().is_empty());
    }

    #[test]
    fn a_camera_asks_the_backend_for_the_device_and_size_and_starts_only_when_told() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (backend, seen) = backend(false);
        let camera = Camera::with_backend(
            &backend,
            CameraOptions {
                device_id: "/dev/video2".to_owned(),
                width: 640,
                height: 480,
                mirrored: false,
            },
        );

        let request = seen.request.lock().unwrap().clone().unwrap();

        assert_eq!(request.device_id, "/dev/video2");
        assert_eq!((request.width, request.height), (640, 480));
        assert!(!camera.mirrored());
        assert_eq!(seen.started.load(Ordering::SeqCst), 0);
        assert!(!camera.is_running());
        assert_eq!(backend.cameras().len(), 1);
    }

    #[test]
    fn a_started_camera_runs_and_its_frames_from_another_thread_give_it_a_size() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (backend, seen) = backend(false);
        let camera = Camera::with_backend(&backend, CameraOptions::default());

        assert_eq!(camera.size(), Size::default());

        camera.start();
        camera.start();

        assert!(camera.is_running());
        assert_eq!(seen.started.load(Ordering::SeqCst), 1, "started once");

        // The capture thread pushed a frame; the size is known once the UI thread has the task.
        camera.stop();
        run_ui_tasks();

        assert_eq!(camera.size(), Size::new(16.0, 9.0));
        assert!(!camera.is_running());
        assert!(camera.feed().has_frame());
        assert_eq!(seen.stopped.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_camera_that_fails_to_open_is_not_running_and_says_why() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (backend, seen) = backend(true);
        let camera = Camera::with_backend(&backend, CameraOptions::default());

        camera.start();

        // Stopping waits for the thread of the fake, which has said what went wrong.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);

        while (camera.error().is_empty() || camera.is_running())
            && std::time::Instant::now() < deadline
        {
            run_ui_tasks();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        assert_eq!(camera.error(), "no camera was found");
        assert!(!camera.is_running());

        // Starting again clears the error before it tries.
        camera.start();

        assert_eq!(camera.error(), "");
        assert_eq!(seen.started.load(Ordering::SeqCst), 2);

        camera.stop();
    }

    #[test]
    fn the_engine_is_stopped_when_the_last_copy_of_the_camera_goes() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (backend, seen) = backend(false);
        let camera = Camera::with_backend(&backend, CameraOptions::default());
        let copy = camera.clone();

        camera.start();
        drop(camera);

        assert_eq!(seen.stopped.load(Ordering::SeqCst), 0, "a copy is left");

        drop(copy);

        assert_eq!(seen.stopped.load(Ordering::SeqCst), 1);

        run_ui_tasks();
    }

    #[test]
    fn a_snapshot_is_a_png_of_the_newest_frame_and_there_is_none_before_one() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (backend, _) = backend(false);
        let camera = Camera::with_backend(&backend, CameraOptions::default());

        assert!(camera.snapshot().is_none());

        // Blue, green, red, alpha of each of two pixels.
        camera.feed().push(
            PixelFormat::Bgra,
            2,
            1,
            vec![255, 0, 0, 255, 0, 0, 255, 255],
            false,
        );

        let file = camera.snapshot().unwrap();
        let picture = image::load_from_memory(&file).unwrap().into_rgba8();

        // Not mirrored, though the camera is: the first pixel is blue.
        assert!(camera.mirrored());
        assert_eq!(picture.as_raw(), &[0, 0, 255, 255, 255, 0, 0, 255]);

        run_ui_tasks();
    }

    #[test]
    fn a_backend_with_no_cameras_makes_a_camera_with_an_error() {
        struct NoCameras;

        impl MediaBackend for NoCameras {}

        let backend: Arc<dyn MediaBackend> = Arc::new(NoCameras);
        let camera = Camera::with_backend(&backend, CameraOptions::default());

        assert_eq!(camera.error(), "cameras aren't available on this system");
        assert!(backend.cameras().is_empty());
    }
}
