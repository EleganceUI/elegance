//! A camera captured with Video4Linux2: opened and streamed on a thread of its own.

use super::devices::{device_capture_name, first_camera};
use elg_core::{StackThread, log_warning};
use elg_media::{
    CameraEngine, CameraFormat, CameraRequest, EngineHost, FrameSizes, choose_mode, decode_jpeg,
    pack_frame,
};
use elg_render::display::{FrameData, PixelFormat, YuvMatrix};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use v4l::format::FourCC;
use v4l::framesize::FrameSizeEnum;
use v4l::io::traits::{CaptureStream, Stream as _};
use v4l::video::Capture;
use v4l::{Device, buffer::Type, io::mmap::Stream as MmapStream};

/// How long the capture thread waits for a frame before it looks whether it is to stop, in
/// milliseconds.
const POLL_MILLISECONDS: i32 = 100;

/// The `POLLIN` of poll(2).
const POLLIN: i16 = 1;

/// How many buffers the driver fills in turn.
const BUFFERS: u32 = 4;

const STACK_SIZE: usize = 8 << 20;

/// One camera of the system.
pub struct V4l2Camera {
    request: CameraRequest,
    host: EngineHost,
    thread: Option<(StackThread, Arc<AtomicBool>)>,
}

impl V4l2Camera {
    pub fn new(request: CameraRequest, host: EngineHost) -> Self {
        Self {
            request,
            host,
            thread: None,
        }
    }
}

impl CameraEngine for V4l2Camera {
    fn start(&mut self) {
        // A thread that ended by itself, as when there was no camera, is still held: it is joined,
        // so that a camera that is plugged in later can be started again.
        self.stop();

        let stop = Arc::new(AtomicBool::new(false));
        let (request, host, flag) = (self.request.clone(), self.host.clone(), stop.clone());
        let thread = StackThread::spawn(STACK_SIZE, move || {
            // The library panics where it cannot go on, as when a camera is unplugged while its
            // stream is closed; the app is told what happened, and does not go down with it.
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                capture(&request, &host, &flag);
            }));

            if ran.is_err() {
                fail(&host, "the camera stopped unexpectedly".to_owned());
            }
        });

        match thread {
            Ok(thread) => self.thread = Some((thread, stop)),
            Err(error) => fail(&self.host, format!("can't start the camera: {error}")),
        }
    }

    fn stop(&mut self) {
        if let Some((thread, stop)) = self.thread.take() {
            stop.store(true, Ordering::Release);

            // The thread has at most one wait of 100 ms to finish, and catches its own panics.
            let _ = thread.join();
        }
    }
}

impl Drop for V4l2Camera {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Tells the app why capturing stopped, and that it has.
fn fail(host: &EngineHost, message: String) {
    log_warning(&format!("camera: {message}"));
    host.set_error(message);
    host.set_playing(false);
}

/// What a camera is set to: the format, the size and how long a row of the luma is.
struct Active {
    format: CameraFormat,
    width: u32,
    height: u32,
    stride: u32,
}

/// Opens the camera, streams until `stop`, and closes it. What goes wrong is told to `host`.
fn capture(request: &CameraRequest, host: &EngineHost, stop: &AtomicBool) {
    let path = if request.device_id.is_empty() {
        first_camera()
    } else {
        Some(request.device_id.clone().into())
    };
    let Some(path) = path else {
        return fail(host, "no camera was found".to_owned());
    };
    let shown = path.display().to_string();

    let device = match Device::with_path(&path) {
        Ok(device) => device,
        Err(error) => return fail(host, open_error(&shown, &error)),
    };

    if device_capture_name(&device).is_none() {
        return fail(host, format!("{shown} isn't a camera"));
    }

    let active = match choose_and_set(&device, request) {
        Ok(active) => active,
        Err(message) => return fail(host, message.replace("{path}", &shown)),
    };
    let Ok(mut stream) = MmapStream::with_buffers(&device, Type::VideoCapture, BUFFERS)
        .map_err(|error| fail(host, format!("the camera {shown} can't stream: {error}")))
    else {
        return;
    };

    if let Err(error) = start_stream(&mut stream) {
        return fail(host, format!("the camera {shown} won't start: {error}"));
    }

    let handle = device.handle();
    let mut frames = Mmap {
        stream: &mut stream,
        wait: Box::new(move |milliseconds| handle.poll(POLLIN, milliseconds)),
        first: true,
    };

    if let Err(error) = run(&mut frames, &active, host, stop) {
        fail(host, format!("the camera {shown} stopped: {error}"));
    }
}

/// The message for a camera that cannot be opened.
fn open_error(path: &str, error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::PermissionDenied {
        format!("no permission to use the camera {path} (is the user in the video group?)")
    } else {
        format!("can't open the camera {path}: {error}")
    }
}

/// The mode closest to the request among those the camera has, set on it. The text of an error
/// has `{path}` where the camera's path goes.
fn choose_and_set(device: &Device, request: &CameraRequest) -> Result<Active, String> {
    let formats = formats_of(device);
    let none = "the camera {path} has no format we can show (NV12, YUYV, YUV420 or MJPEG)";
    let mode = choose_mode(&formats, request.width, request.height).ok_or(none)?;
    let mut wanted = device
        .format()
        .map_err(|error| format!("can't read the format of the camera {{path}}: {error}"))?;

    wanted.width = mode.width;
    wanted.height = mode.height;
    wanted.fourcc = fourcc_of(mode.format);

    // The driver may have adjusted the size.
    let set = device
        .set_format(&wanted)
        .map_err(|error| format!("can't set the format of the camera {{path}}: {error}"))?;
    let format = camera_format(&set.fourcc.repr).ok_or(none)?;

    Ok(Active {
        format,
        width: set.width,
        height: set.height,
        stride: set.stride,
    })
}

/// The formats of a camera that are taken, with the sizes of each.
fn formats_of(device: &Device) -> Vec<(CameraFormat, FrameSizes)> {
    let Ok(descriptions) = device.enum_formats() else {
        return Vec::new();
    };

    descriptions
        .into_iter()
        .filter_map(|description| {
            let format = camera_format(&description.fourcc.repr)?;
            let sizes = device.enum_framesizes(description.fourcc).ok()?;

            Some((format, sizes_of(sizes)?))
        })
        .collect()
}

/// The sizes of one format, as the camera lists them: a range when it gives one.
fn sizes_of(sizes: Vec<v4l::framesize::FrameSize>) -> Option<FrameSizes> {
    let mut discrete = Vec::new();

    for size in sizes {
        match size.size {
            FrameSizeEnum::Discrete(size) => discrete.push((size.width, size.height)),
            FrameSizeEnum::Stepwise(range) => {
                return Some(FrameSizes::Range {
                    min: (range.min_width, range.min_height),
                    max: (range.max_width, range.max_height),
                });
            }
        }
    }

    (!discrete.is_empty()).then_some(FrameSizes::Discrete(discrete))
}

fn camera_format(code: &[u8; 4]) -> Option<CameraFormat> {
    match code {
        b"NV12" => Some(CameraFormat::Nv12),
        b"YUYV" => Some(CameraFormat::Yuyv),
        b"YU12" => Some(CameraFormat::Yuv420),
        b"MJPG" => Some(CameraFormat::Mjpeg),
        _ => None,
    }
}

fn fourcc_of(format: CameraFormat) -> FourCC {
    FourCC::new(match format {
        CameraFormat::Nv12 => b"NV12",
        CameraFormat::Yuyv => b"YUYV",
        CameraFormat::Yuv420 => b"YU12",
        CameraFormat::Mjpeg => b"MJPG",
    })
}

/// Queues the buffers and starts the stream, which the library would do itself at its first
/// frame: here it is done first, so that the waiting for frames can be interrupted by a stop.
fn start_stream(stream: &mut MmapStream<'_>) -> io::Result<()> {
    for index in 0..BUFFERS as usize {
        CaptureStream::queue(stream, index)?;
    }

    stream.start()
}

/// Where the frames come from: waiting for one and taking it.
trait Frames {
    /// Whether a frame is ready, after waiting at most `milliseconds`.
    fn ready(&mut self, milliseconds: i32) -> io::Result<bool>;

    /// The bytes of the next frame, which is ready.
    fn take(&mut self) -> io::Result<&[u8]>;
}

/// The frames of an open stream.
struct Mmap<'a, 'd> {
    stream: &'a mut MmapStream<'d>,
    wait: Box<dyn Fn(i32) -> io::Result<i32> + 'a>,
    /// Nothing was taken yet, and the library has no buffer to give back.
    first: bool,
}

impl Frames for Mmap<'_, '_> {
    fn ready(&mut self, milliseconds: i32) -> io::Result<bool> {
        readiness((self.wait)(milliseconds))
    }

    fn take(&mut self) -> io::Result<&[u8]> {
        if self.first {
            // The library gives back the buffer of the frame before when it is asked for the next,
            // and so there has to be one: the first frame is taken and let go.
            self.first = false;
            CaptureStream::dequeue(self.stream)?;

            return Ok(&[]);
        }

        let (data, meta) = CaptureStream::next(self.stream)?;

        // A buffer the driver marks as wrong is let go, as an empty frame is.
        if meta.flags.contains(v4l::buffer::Flags::ERROR) {
            return Ok(&[]);
        }

        let used = (meta.bytesused as usize).min(data.len());

        Ok(&data[..used])
    }
}

/// What the wait of poll(2) says: how many are ready. A signal that interrupts the wait is not a
/// failure of the camera, and only means that there is no frame yet.
fn readiness(waited: io::Result<i32>) -> io::Result<bool> {
    match waited {
        Ok(ready) => Ok(ready > 0),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(false),
        Err(error) => Err(error),
    }
}

/// Gives frames to the host until told to stop. An error is what ended it.
fn run(
    frames: &mut dyn Frames,
    active: &Active,
    host: &EngineHost,
    stop: &AtomicBool,
) -> io::Result<()> {
    while !stop.load(Ordering::Acquire) {
        if !frames.ready(POLL_MILLISECONDS)? {
            continue;
        }

        let data = frames.take()?;

        deliver(host, active, data);
    }

    Ok(())
}

/// Pushes one frame to the host, brought to the layout the renderer takes. A frame that cannot
/// be read, which a camera now and then sends, is let go.
fn deliver(host: &EngineHost, active: &Active, data: &[u8]) {
    if data.is_empty() {
        return;
    }

    let frame =
        match active.format.pixel_format() {
            None => decode_jpeg(data).map(|(width, height, bgra)| FrameData {
                format: PixelFormat::Bgra,
                width,
                height,
                pixels: bgra.into(),
                matrix: None,
                full_range: true,
            }),
            Some(format) => pack_frame(format, data, active.width, active.height, active.stride)
                .map(|pixels| FrameData {
                    format,
                    width: active.width,
                    height: active.height,
                    pixels: pixels.into(),
                    // Webcams are Rec. 601, and send the limited range.
                    matrix: Some(YuvMatrix::Bt601),
                    full_range: false,
                }),
        };

    if let Some(frame) = frame {
        host.frames().push_data(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_core::ui_tasks::run_ui_tasks;
    use elg_geometry::Size;
    use elg_media::{Camera, CameraOptions, MediaBackend};
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// What a test is given when the camera asks the backend for an engine.
    struct Capture {
        host: Mutex<Option<EngineHost>>,
    }

    struct Idle;

    impl CameraEngine for Idle {
        fn start(&mut self) {}

        fn stop(&mut self) {}
    }

    impl MediaBackend for Capture {
        fn open_camera(
            &self,
            _: &CameraRequest,
            host: EngineHost,
        ) -> Result<Box<dyn CameraEngine>, String> {
            *self.host.lock().unwrap() = Some(host);

            Ok(Box::new(Idle))
        }
    }

    /// A camera of the app and the host that its frames and errors go to.
    fn camera() -> (Camera, EngineHost) {
        let backend = Arc::new(Capture {
            host: Mutex::new(None),
        });
        let as_backend: Arc<dyn MediaBackend> = backend.clone();
        let camera = Camera::with_backend(&as_backend, CameraOptions::default());
        let host = backend.host.lock().unwrap().take().unwrap();

        (camera, host)
    }

    /// Frames that are made up: each is ready or not, and the last takes the stop.
    struct Made {
        script: VecDeque<io::Result<Option<Vec<u8>>>>,
        stop: Arc<AtomicBool>,
        taken: Vec<u8>,
    }

    impl Frames for Made {
        fn ready(&mut self, _: i32) -> io::Result<bool> {
            match self.script.front() {
                Some(Ok(Some(_))) => Ok(true),
                Some(Ok(None)) => {
                    self.script.pop_front();

                    Ok(false)
                }
                Some(Err(_)) => Err(self.script.pop_front().unwrap().unwrap_err()),
                None => {
                    self.stop.store(true, Ordering::Release);

                    Ok(false)
                }
            }
        }

        fn take(&mut self) -> io::Result<&[u8]> {
            self.taken = self.script.pop_front().unwrap()?.unwrap();

            Ok(&self.taken)
        }
    }

    fn nv12(height: u32, stride: u32) -> Vec<u8> {
        let rows = height + height.div_ceil(2);

        vec![128; (stride * rows) as usize]
    }

    fn active(format: CameraFormat, width: u32, height: u32, stride: u32) -> Active {
        Active {
            format,
            width,
            height,
            stride,
        }
    }

    #[test]
    fn frames_with_padding_reach_the_camera_packed_and_waiting_looks_for_the_stop() {
        let _tasks = elg_media_test_lock();
        let (camera, host) = camera();
        let stop = Arc::new(AtomicBool::new(false));
        let mut frames = Made {
            script: VecDeque::from([
                Ok(None),
                Ok(Some(nv12(2, 8))),
                Ok(Some(Vec::new())),
                Ok(None),
            ]),
            stop: stop.clone(),
            taken: Vec::new(),
        };

        let ended = run(
            &mut frames,
            &active(CameraFormat::Nv12, 4, 2, 8),
            &host,
            &stop,
        );

        run_ui_tasks();

        assert!(ended.is_ok());
        assert_eq!(camera.size(), Size::new(4.0, 2.0));

        let frame = camera.feed().source().frame().unwrap();

        assert_eq!(frame.format, PixelFormat::Nv12);
        assert_eq!(frame.pixels.len(), 12, "the padding of the rows is gone");
        assert_eq!(frame.matrix, YuvMatrix::Bt601);
        assert!(!frame.full_range);
    }

    #[test]
    fn a_frame_that_is_too_short_is_let_go_and_the_next_one_is_shown() {
        let _tasks = elg_media_test_lock();
        let (camera, host) = camera();
        let stop = Arc::new(AtomicBool::new(false));
        let mut frames = Made {
            script: VecDeque::from([Ok(Some(vec![1, 2, 3])), Ok(Some(nv12(2, 4)))]),
            stop: stop.clone(),
            taken: Vec::new(),
        };

        run(
            &mut frames,
            &active(CameraFormat::Nv12, 4, 2, 4),
            &host,
            &stop,
        )
        .unwrap();
        run_ui_tasks();

        assert_eq!(camera.size(), Size::new(4.0, 2.0));
    }

    #[test]
    fn a_failure_of_the_stream_ends_the_loop_with_what_it_was() {
        let _tasks = elg_media_test_lock();
        let (_camera, host) = camera();
        let stop = Arc::new(AtomicBool::new(false));
        let mut frames = Made {
            script: VecDeque::from([Err(io::Error::other("gone"))]),
            stop: stop.clone(),
            taken: Vec::new(),
        };

        let ended = run(
            &mut frames,
            &active(CameraFormat::Nv12, 4, 2, 4),
            &host,
            &stop,
        );

        assert_eq!(ended.unwrap_err().to_string(), "gone");

        run_ui_tasks();
    }

    #[test]
    fn a_camera_that_cannot_be_opened_says_why() {
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);

        assert_eq!(
            open_error("/dev/video0", &denied),
            "no permission to use the camera /dev/video0 (is the user in the video group?)"
        );
        assert_eq!(
            open_error("/dev/video9", &io::Error::from(io::ErrorKind::NotFound)),
            "can't open the camera /dev/video9: entity not found"
        );
    }

    #[test]
    fn an_interrupted_wait_is_no_frame_yet_and_other_failures_are_failures() {
        assert!(readiness(Ok(1)).unwrap());
        assert!(!readiness(Ok(0)).unwrap());
        assert!(!readiness(Err(io::Error::from(io::ErrorKind::Interrupted))).unwrap());
        assert!(readiness(Err(io::Error::other("gone"))).is_err());
    }

    #[test]
    fn the_four_character_codes_are_the_formats_of_the_camera() {
        assert_eq!(camera_format(b"NV12"), Some(CameraFormat::Nv12));
        assert_eq!(camera_format(b"YUYV"), Some(CameraFormat::Yuyv));
        assert_eq!(camera_format(b"YU12"), Some(CameraFormat::Yuv420));
        assert_eq!(camera_format(b"MJPG"), Some(CameraFormat::Mjpeg));
        assert_eq!(camera_format(b"RGB3"), None);
        assert_eq!(fourcc_of(CameraFormat::Yuv420).repr, *b"YU12");
    }

    #[test]
    fn a_start_with_no_camera_says_so_and_stops_cleanly() {
        let _tasks = elg_media_test_lock();
        let (camera, host) = camera();
        let request = CameraRequest {
            device_id: "/no/such/video0".to_owned(),
            width: 640,
            height: 480,
        };
        let mut engine = V4l2Camera::new(request, host);

        engine.start();
        engine.start();
        engine.stop();

        // The thread said what went wrong, and that it is not capturing.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);

        while camera.error().is_empty() && std::time::Instant::now() < deadline {
            run_ui_tasks();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        assert!(
            camera
                .error()
                .starts_with("can't open the camera /no/such/video0"),
            "{}",
            camera.error()
        );
        assert!(!camera.is_running());
    }

    /// A backend whose cameras are the Linux ones.
    struct Real;

    impl MediaBackend for Real {
        fn open_camera(
            &self,
            request: &CameraRequest,
            host: EngineHost,
        ) -> Result<Box<dyn CameraEngine>, String> {
            Ok(Box::new(V4l2Camera::new(request.clone(), host)))
        }
    }

    #[test]
    fn a_camera_that_failed_to_open_can_be_started_again_and_says_so_again() {
        let _tasks = elg_media_test_lock();
        let backend: Arc<dyn MediaBackend> = Arc::new(Real);
        let camera = Camera::with_backend(
            &backend,
            CameraOptions {
                device_id: "/no/such/video0".to_owned(),
                ..CameraOptions::default()
            },
        );
        let wait_for_error = |camera: &Camera| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);

            while camera.error().is_empty() && std::time::Instant::now() < deadline {
                run_ui_tasks();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };

        camera.start();
        wait_for_error(&camera);

        assert!(camera.error().starts_with("can't open the camera"));
        assert!(!camera.is_running());

        // Starting clears the error and tries again: the thread of the first try is not in the way.
        camera.start();

        assert_eq!(camera.error(), "");

        wait_for_error(&camera);

        assert!(
            camera.error().starts_with("can't open the camera"),
            "{}",
            camera.error()
        );
        assert!(!camera.is_running());
    }

    /// The queue of UI tasks is the process's: the tests that run it take turns.
    fn elg_media_test_lock() -> std::sync::MutexGuard<'static, ()> {
        static TASKS: Mutex<()> = Mutex::new(());

        TASKS.lock().unwrap_or_else(|e| e.into_inner())
    }
}
