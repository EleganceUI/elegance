//! Cameras on Windows: the devices of video capture of Media Foundation, each read by a source reader on a thread of
//! its own. The reader converts what the camera gives (NV12, YUY2, MJPEG, ...) to NV12, and the camera's mode that is
//! closest to the size asked for is chosen with `choose_mode`, as on the other systems.

use super::{attributes, device_sources, functions, media_type, source_reader};
use elg_core::{StackThread, log_warning};
use elg_media::{
    CameraDevice, CameraEngine, CameraFormat, CameraRequest, EngineHost, FrameSizes, choose_mode,
    pack_frame,
};
use elg_render::display::{FrameData, PixelFormat};
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFMediaSource, IMFMediaType, IMFSample, IMFSourceReader,
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MFMediaType_Video, MFVideoFormat_MJPG,
    MFVideoFormat_NV12, MFVideoFormat_YUY2,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, PWSTR};

const STACK_SIZE: usize = 1 << 20;
/// The most types of a camera that are looked at.
const MOST_TYPES: u32 = 512;

fn stream() -> u32 {
    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32
}

/// The devices of video capture.
fn capture_devices() -> Vec<IMFActivate> {
    let Ok(wanted) = attributes(1) else {
        return Vec::new();
    };

    // SAFETY: a method of the store of attributes.
    let set = unsafe {
        wanted.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
    };

    if set.is_err() {
        return Vec::new();
    }

    device_sources(&wanted)
}

/// A text attribute of a device.
fn text_of(device: &IMFActivate, key: &GUID) -> Option<String> {
    let mut text = PWSTR::null();
    let mut length = 0;

    // SAFETY: a method of the device, which gives a text that this frees.
    unsafe {
        device
            .GetAllocatedString(key, &mut text, &mut length)
            .ok()?;

        let value = text.to_string().ok();

        CoTaskMemFree(Some(text.0 as *const c_void));

        value
    }
}

/// The cameras the system has, by the symbolic links of their devices.
pub(super) fn cameras() -> Vec<CameraDevice> {
    capture_devices()
        .iter()
        .filter_map(|device| {
            Some(CameraDevice {
                id: text_of(
                    device,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                )?,
                name: text_of(device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME).unwrap_or_default(),
            })
        })
        .collect()
}

/// One camera of the system.
pub struct MfCamera {
    request: CameraRequest,
    host: EngineHost,
    thread: Option<(StackThread, Arc<AtomicBool>)>,
}

impl MfCamera {
    pub fn new(request: CameraRequest, host: EngineHost) -> Self {
        Self {
            request,
            host,
            thread: None,
        }
    }
}

impl CameraEngine for MfCamera {
    fn start(&mut self) {
        self.stop();

        let stop = Arc::new(AtomicBool::new(false));
        let (request, host, flag) = (self.request.clone(), self.host.clone(), stop.clone());
        let thread = StackThread::spawn(STACK_SIZE, move || capture(&request, &host, &flag));

        match thread {
            Ok(thread) => self.thread = Some((thread, stop)),
            Err(error) => fail(&self.host, format!("can't start the camera: {error}")),
        }
    }

    fn stop(&mut self) {
        if let Some((thread, stop)) = self.thread.take() {
            stop.store(true, Ordering::Release);

            // The thread waits for one picture at most, and shuts the camera down before it ends.
            let _ = thread.join();
        }
    }
}

impl Drop for MfCamera {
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

/// What the reader gives: the size of its pictures and how long a row of the luma is.
struct Active {
    width: u32,
    height: u32,
    stride: u32,
}

fn size_of(media: &IMFMediaType) -> Option<(u32, u32)> {
    // SAFETY: a method of the media type; the size is the width in the high half and the height in the low.
    let packed = unsafe { media.GetUINT64(&MF_MT_FRAME_SIZE) }.ok()?;

    Some(((packed >> 32) as u32, packed as u32))
}

/// How much the format of a type of the camera is preferred: what needs no decoding first.
fn rank_of(media: &IMFMediaType) -> i32 {
    // SAFETY: a method of the media type.
    match unsafe { media.GetGUID(&MF_MT_SUBTYPE) } {
        Ok(format) if format == MFVideoFormat_NV12 => 3,
        Ok(format) if format == MFVideoFormat_YUY2 => 2,
        Ok(format) if format == MFVideoFormat_MJPG => 1,
        _ => 0,
    }
}

/// The type of the camera closest to the size asked for, set on the reader, and NV12 asked of the reader.
fn choose_and_set(reader: &IMFSourceReader, request: &CameraRequest) -> Result<Active, String> {
    // SAFETY: methods of the reader and of media types.
    unsafe {
        let types: Vec<(IMFMediaType, (u32, u32))> = (0..MOST_TYPES)
            .map_while(|index| reader.GetNativeMediaType(stream(), index).ok())
            .filter_map(|media| {
                let size = size_of(&media)?;

                Some((media, size))
            })
            .collect();
        let sizes = types.iter().map(|(_, size)| *size).collect();
        let mode = choose_mode(
            &[(CameraFormat::Nv12, FrameSizes::Discrete(sizes))],
            request.width,
            request.height,
        )
        .ok_or("the camera has no format")?;
        let native = types
            .into_iter()
            .filter(|(_, size)| *size == (mode.width, mode.height))
            .max_by_key(|(media, _)| rank_of(media))
            .map(|(media, _)| media)
            .ok_or("the camera has no format")?;
        let set_failed = |error: windows::core::Error| {
            format!("the camera can't be set up: {}", error.message())
        };

        reader
            .SetCurrentMediaType(stream(), None, &native)
            .map_err(set_failed)?;

        let wanted = media_type()?;

        wanted
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .and_then(|()| wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12))
            .and_then(|()| reader.SetCurrentMediaType(stream(), None, &wanted))
            .map_err(|error| {
                format!(
                    "the camera's pictures can't be had as NV12: {}",
                    error.message()
                )
            })?;

        let current = reader.GetCurrentMediaType(stream()).map_err(set_failed)?;
        let (width, height) = size_of(&current).ok_or("the camera's size is not known")?;
        let stride = current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|stride| (stride as i32).unsigned_abs())
            .unwrap_or(width);

        Ok(Active {
            width,
            height,
            stride,
        })
    }
}

/// The source of the device that was asked for, or of the first, and a reader of it that converts its pictures.
fn open(request: &CameraRequest) -> Result<(IMFMediaSource, IMFSourceReader), String> {
    let devices = capture_devices();
    let device = if request.device_id.is_empty() {
        devices.into_iter().next()
    } else {
        devices.into_iter().find(|device| {
            text_of(
                device,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            )
            .as_deref()
                == Some(request.device_id.as_str())
        })
    };
    let device = device.ok_or("no camera was found")?;
    let settings = attributes(1)?;

    // SAFETY: methods of the device and of the store of attributes.
    unsafe {
        let source: IMFMediaSource = device.ActivateObject().map_err(|error| {
            format!(
                "the camera can't be opened (is another program using it?): {}",
                error.message()
            )
        })?;

        settings
            .SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)
            .map_err(|error| format!("the camera can't be set up: {}", error.message()))?;

        let reader = source_reader(&source, &settings)?;

        Ok((source, reader))
    }
}

/// Opens the camera, reads it until `stop`, and shuts it down. What goes wrong is told to `host`.
fn capture(request: &CameraRequest, host: &EngineHost, stop: &AtomicBool) {
    if let Err(message) = functions() {
        return fail(host, message);
    }

    let (source, reader) = match open(request) {
        Ok(opened) => opened,
        Err(message) => return fail(host, message),
    };

    match choose_and_set(&reader, request) {
        Ok(active) => read(&reader, &active, host, stop),
        Err(message) => fail(host, message),
    }

    // SAFETY: the source lets go of the camera.
    unsafe {
        let _ = source.Shutdown();
    }
}

fn read(reader: &IMFSourceReader, active: &Active, host: &EngineHost, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        let mut flags = 0;
        let mut sample = None;

        // SAFETY: a method of the reader, which waits for the next picture.
        let read = unsafe {
            reader.ReadSample(stream(), 0, None, Some(&mut flags), None, Some(&mut sample))
        };

        if let Err(error) = read {
            return fail(host, format!("the camera stopped: {}", error.message()));
        }

        if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
            return fail(host, "the camera stopped".to_owned());
        }

        if let Some(frame) = sample.and_then(|sample| frame_of(&sample, active)) {
            host.frames().push_data(frame);
        }
    }
}

/// The picture of a sample, packed.
fn frame_of(sample: &IMFSample, active: &Active) -> Option<FrameData> {
    // SAFETY: methods of the sample and of its buffer, which is locked while it is read.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer().ok()?;
        let mut data = std::ptr::null_mut();
        let mut length = 0;

        buffer.Lock(&mut data, None, Some(&mut length)).ok()?;

        let pixels = if data.is_null() {
            None
        } else {
            let bytes = std::slice::from_raw_parts(data, length as usize);

            pack_frame(
                PixelFormat::Nv12,
                bytes,
                active.width,
                active.height,
                active.stride,
            )
        };

        let _ = buffer.Unlock();

        Some(FrameData {
            format: PixelFormat::Nv12,
            width: active.width,
            height: active.height,
            pixels: pixels?.into(),
            matrix: None,
            full_range: false,
        })
    }
}
