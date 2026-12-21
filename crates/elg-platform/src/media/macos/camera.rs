//! Cameras on macOS: an `AVCaptureSession` from the camera to an `AVCaptureVideoDataOutput` of NV12, whose delegate
//! is given each picture on a queue of its own and pushes it to the camera's feed. The session is set up, run and
//! stopped on a thread of the engine, which first asks for the permission to use the camera where it was not given
//! yet (macOS asks the person once).

use super::{
    AVMediaTypeVideo, CMFormatDescription, CMSampleBuffer, dimensions_of, frame_of_sample,
    nv12_settings,
};
use elg_core::{StackThread, log_warning};
use elg_media::{
    CameraDevice, CameraEngine, CameraFormat, CameraRequest, EngineHost, FrameSizes, choose_mode,
};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSArray, NSString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// How long the thread waits before it looks again whether it is to stop.
const WAIT: Duration = Duration::from_millis(50);
const STACK_SIZE: usize = 1 << 20;
/// `AVAuthorizationStatusNotDetermined` and `AVAuthorizationStatusAuthorized`.
const NOT_ASKED: isize = 0;
const ALLOWED: isize = 3;

unsafe extern "C" {
    fn dispatch_queue_create(
        label: *const std::ffi::c_char,
        attributes: *mut std::ffi::c_void,
    ) -> *mut AnyObject;
}

/// The cameras the system has, by their unique identifiers.
pub(super) fn cameras() -> Vec<CameraDevice> {
    autoreleasepool(|_| {
        devices()
            .iter()
            .filter_map(|device| {
                // SAFETY: properties of AVCaptureDevice.
                let (id, name) = unsafe {
                    let id: Option<Retained<NSString>> = msg_send![&*device, uniqueID];
                    let name: Option<Retained<NSString>> = msg_send![&*device, localizedName];

                    (id?, name)
                };

                Some(CameraDevice {
                    id: id.to_string(),
                    name: name.map(|name| name.to_string()).unwrap_or_default(),
                })
            })
            .collect()
    })
}

/// The devices of video. The list of all of them (`devicesWithMediaType:`) is the call that every macOS has; the
/// discovery session that replaces it names its kinds of camera by constants that older systems do not have.
fn devices() -> Retained<NSArray<AnyObject>> {
    let Some(class) = AnyClass::get(c"AVCaptureDevice") else {
        return NSArray::new();
    };

    // SAFETY: a class method of AVCaptureDevice, with the type of the media of a camera.
    let devices: Option<Retained<NSArray<AnyObject>>> =
        unsafe { msg_send![class, devicesWithMediaType: AVMediaTypeVideo] };

    devices.unwrap_or_default()
}

/// What the delegate of the output holds: the host, which `stop` takes so that nothing is pushed after it.
struct Taker {
    host: Mutex<Option<EngineHost>>,
}

define_class!(
    // SAFETY: NSObject has no rules for a subclass, and this has no `Drop`. The output calls it on its queue.
    #[unsafe(super(NSObject))]
    #[name = "ElgCameraFrames"]
    #[ivars = Taker]
    struct Frames;

    impl Frames {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn output(&self, _output: *mut AnyObject, sample: *mut CMSampleBuffer, _connection: *mut AnyObject) {
            let Some(frame) = frame_of_sample(sample) else {
                return;
            };

            if let Ok(host) = self.ivars().host.lock()
                && let Some(host) = host.as_ref()
            {
                host.frames().push_data(frame);
            }
        }
    }

    unsafe impl NSObjectProtocol for Frames {}
);

impl Frames {
    fn new(host: EngineHost) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Taker {
            host: Mutex::new(Some(host)),
        });

        // SAFETY: the initializer of NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

/// One camera of the system.
pub struct AvCamera {
    request: CameraRequest,
    host: EngineHost,
    thread: Option<(StackThread, Arc<AtomicBool>)>,
}

impl AvCamera {
    pub fn new(request: CameraRequest, host: EngineHost) -> Self {
        Self {
            request,
            host,
            thread: None,
        }
    }
}

impl CameraEngine for AvCamera {
    fn start(&mut self) {
        self.stop();

        let stop = Arc::new(AtomicBool::new(false));
        let (request, host, flag) = (self.request.clone(), self.host.clone(), stop.clone());
        let thread = StackThread::spawn(STACK_SIZE, move || {
            autoreleasepool(|_| capture(&request, &host, &flag));
        });

        match thread {
            Ok(thread) => self.thread = Some((thread, stop)),
            Err(error) => fail(&self.host, format!("can't start the camera: {error}")),
        }
    }

    fn stop(&mut self) {
        if let Some((thread, stop)) = self.thread.take() {
            stop.store(true, Ordering::Release);

            // The thread stops the session and takes the host from the delegate before it ends.
            let _ = thread.join();
        }
    }
}

impl Drop for AvCamera {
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

/// Whether the program may use the camera, asked of the person where it was not asked yet; false also when `stop`
/// came while the question was open.
fn allowed(stop: &AtomicBool) -> bool {
    let Some(class) = AnyClass::get(c"AVCaptureDevice") else {
        return false;
    };
    // SAFETY: a class method of AVCaptureDevice.
    let status: isize =
        unsafe { msg_send![class, authorizationStatusForMediaType: AVMediaTypeVideo] };

    if status != NOT_ASKED {
        return status == ALLOWED;
    }

    let (answer, answered) = mpsc::channel();
    let handler = block2::RcBlock::new(move |granted: Bool| {
        let _ = answer.send(granted.as_bool());
    });

    // SAFETY: as above; the framework calls the handler once, on a queue of its own.
    unsafe {
        let _: () = msg_send![class, requestAccessForMediaType: AVMediaTypeVideo, completionHandler: &*handler];
    }

    loop {
        match answered.recv_timeout(WAIT) {
            Ok(granted) => return granted,
            Err(mpsc::RecvTimeoutError::Timeout) if !stop.load(Ordering::Acquire) => {}
            Err(_) => return false,
        }
    }
}

/// The device that was asked for, or the system's default camera.
fn device_for(request: &CameraRequest) -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"AVCaptureDevice")?;

    // SAFETY: class methods of AVCaptureDevice.
    unsafe {
        if request.device_id.is_empty() {
            msg_send![class, defaultDeviceWithMediaType: AVMediaTypeVideo]
        } else {
            let id = NSString::from_str(&request.device_id);

            msg_send![class, deviceWithUniqueID: &*id]
        }
    }
}

/// The format of the device closest to the size asked for; the output turns any of them into NV12.
fn format_for(device: &AnyObject, request: &CameraRequest) -> Option<Retained<AnyObject>> {
    // SAFETY: properties of AVCaptureDevice and of its formats.
    let formats: Retained<NSArray<AnyObject>> = unsafe { msg_send![device, formats] };
    let sized: Vec<(Retained<AnyObject>, (u32, u32))> = formats
        .iter()
        .filter_map(|format| {
            // SAFETY: as above.
            let description: *mut CMFormatDescription =
                unsafe { msg_send![&*format, formatDescription] };

            Some((format.clone(), dimensions_of(description)?))
        })
        .collect();
    let sizes = sized.iter().map(|(_, size)| *size).collect();
    let mode = choose_mode(
        &[(CameraFormat::Nv12, FrameSizes::Discrete(sizes))],
        request.width,
        request.height,
    )?;

    sized
        .into_iter()
        .find(|(_, size)| *size == (mode.width, mode.height))
        .map(|(format, _)| format)
}

/// Opens the camera, runs its session until `stop`, and stops it. What goes wrong is told to `host`.
fn capture(request: &CameraRequest, host: &EngineHost, stop: &AtomicBool) {
    // With no camera there is nothing to ask permission for, and where nobody can answer the question
    // (a machine with no one at it) asking would wait for ever.
    let Some(device) = device_for(request) else {
        if !stop.load(Ordering::Acquire) {
            fail(host, "no camera was found".to_owned());
        }

        return;
    };

    if !allowed(stop) {
        if !stop.load(Ordering::Acquire) {
            fail(
                host,
                "no permission to use the camera: allow it in Privacy & Security, Camera"
                    .to_owned(),
            );
        }

        return;
    }

    let frames = Frames::new(host.clone());
    let session = match running_session(&device, request, &frames) {
        Ok(session) => session,
        Err(message) => return fail(host, message),
    };

    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(WAIT);
    }

    // SAFETY: a method of AVCaptureSession, which returns once the session stopped.
    unsafe {
        let _: () = msg_send![&session, stopRunning];
    }

    // A picture that the queue still holds finds no host.
    if let Ok(mut taken) = frames.ivars().host.lock() {
        taken.take();
    }
}

/// A session from `device` to an output of NV12 that gives its pictures to `frames`, running.
fn running_session(
    device: &AnyObject,
    request: &CameraRequest,
    frames: &Frames,
) -> Result<Retained<AnyObject>, String> {
    let class = |name: &std::ffi::CStr| {
        AnyClass::get(name).ok_or_else(|| "AVFoundation's capture classes are missing".to_owned())
    };
    let (session_class, input_class, output_class) = (
        class(c"AVCaptureSession")?,
        class(c"AVCaptureDeviceInput")?,
        class(c"AVCaptureVideoDataOutput")?,
    );

    // SAFETY: the classes, initializers and methods of AVFoundation's capture, with the arguments they take; the
    // queue is made here and the output keeps it.
    unsafe {
        let session: Retained<AnyObject> = msg_send![session_class, new];
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let input: Option<Retained<AnyObject>> =
            msg_send![input_class, deviceInputWithDevice: device, error: &mut error];
        let input = input.ok_or_else(|| {
            "the camera can't be opened (is another program using it?)".to_owned()
        })?;
        let output: Retained<AnyObject> = msg_send![output_class, new];
        let settings = nv12_settings();
        let queue = dispatch_queue_create(c"Elegance camera".as_ptr(), std::ptr::null_mut());
        let queue = Retained::from_raw(queue)
            .ok_or_else(|| "no queue for the camera's pictures".to_owned())?;

        let _: () = msg_send![&output, setVideoSettings: &*settings];
        let _: () = msg_send![&output, setAlwaysDiscardsLateVideoFrames: Bool::YES];
        let _: () = msg_send![&output, setSampleBufferDelegate: frames, queue: &*queue];
        let _: () = msg_send![&session, beginConfiguration];

        let input_fits: Bool = msg_send![&session, canAddInput: &*input];
        let output_fits: Bool = msg_send![&session, canAddOutput: &*output];

        if !input_fits.as_bool() || !output_fits.as_bool() {
            let _: () = msg_send![&session, commitConfiguration];

            return Err("the camera can't be captured from".to_owned());
        }

        let _: () = msg_send![&session, addInput: &*input];
        let _: () = msg_send![&session, addOutput: &*output];

        // The format is set while the device is locked, from before the session runs until after, or the session
        // sets the one of its preset.
        let locked: Bool =
            msg_send![device, lockForConfiguration: std::ptr::null_mut::<*mut AnyObject>()];

        if locked.as_bool()
            && let Some(format) = format_for(device, request)
        {
            let _: () = msg_send![device, setActiveFormat: &*format];
        }

        let _: () = msg_send![&session, commitConfiguration];
        let _: () = msg_send![&session, startRunning];

        if locked.as_bool() {
            let _: () = msg_send![device, unlockForConfiguration];
        }

        let running: Bool = msg_send![&session, isRunning];

        if !running.as_bool() {
            return Err("the camera didn't start".to_owned());
        }

        Ok(session)
    }
}
