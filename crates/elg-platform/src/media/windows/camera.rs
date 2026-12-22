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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFActivate, IMFMediaBuffer, IMFMediaSource, IMFMediaType, IMFSample,
    IMFSourceReader, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MFMediaType_Video, MFVideoFormat_MJPG, MFVideoFormat_NV12,
    MFVideoFormat_YUY2,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, Interface, PWSTR};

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
    let _com = super::ComGuard::enter();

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

/// An `IMFMediaSource` sent to the stop handle so `MfCamera::stop()` can invoke `Shutdown()`
/// and unblock a stalled synchronous `IMFSourceReader::ReadSample()` call.
struct SendSource(IMFMediaSource);

// SAFETY: `IMFMediaSource::Shutdown` is explicitly thread-safe in Media Foundation and is the
// documented way to cancel pending blocking reads from another thread.
unsafe impl Send for SendSource {}

/// Shared cancellation state between the UI thread (`MfCamera::stop`) and the capture thread.
struct StopState {
    stopped: bool,
    source: Option<SendSource>,
}

/// Ensures an activated `IMFMediaSource` is always shut down when dropped, even on error paths.
struct SourceGuard(IMFMediaSource);

impl SourceGuard {
    fn source(&self) -> &IMFMediaSource {
        &self.0
    }
}

impl Drop for SourceGuard {
    fn drop(&mut self) {
        // SAFETY: `Shutdown` is idempotent and releases the camera hardware.
        unsafe {
            let _ = self.0.Shutdown();
        }
    }
}

/// One camera of the system.
pub struct MfCamera {
    request: CameraRequest,
    host: EngineHost,
    thread: Option<(StackThread, Arc<AtomicBool>, Arc<Mutex<StopState>>)>,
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
        let state = Arc::new(Mutex::new(StopState {
            stopped: false,
            source: None,
        }));
        let (request, host, flag, handle) = (
            self.request.clone(),
            self.host.clone(),
            stop.clone(),
            state.clone(),
        );
        let thread = StackThread::spawn(STACK_SIZE, move || {
            capture(&request, &host, &flag, &handle);
        });

        match thread {
            Ok(thread) => self.thread = Some((thread, stop, state)),
            Err(error) => fail(&self.host, format!("can't start the camera: {error}")),
        }
    }

    fn stop(&mut self) {
        if let Some((thread, stop, state)) = self.thread.take() {
            stop.store(true, Ordering::Release);

            // Shut down the active media source before joining so a stalled synchronous
            // `ReadSample` unblocks immediately rather than deadlocking the UI thread.
            let active_source = {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                guard.stopped = true;
                guard.source.take()
            };

            if let Some(source) = active_source {
                // SAFETY: `IMFMediaSource::Shutdown` is thread-safe and idempotent.
                unsafe {
                    let _ = source.0.Shutdown();
                }
            }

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

/// What the reader gives: the size of its pictures, how long a row of the luma is, and whether rows
/// are stored bottom-up (negative `MF_MT_DEFAULT_STRIDE`).
struct Active {
    width: u32,
    height: u32,
    stride: u32,
    bottom_up: bool,
}

fn size_of(media: &IMFMediaType) -> Option<(u32, u32)> {
    // SAFETY: a method of the media type; the size is the width in the high half and the height in the low.
    let packed = unsafe { media.GetUINT64(&MF_MT_FRAME_SIZE) }.ok()?;

    Some(((packed >> 32) as u32, packed as u32))
}

/// Queries the reader's current negotiated video dimensions, stride, and row orientation.
fn active_of(reader: &IMFSourceReader) -> Result<Active, String> {
    // SAFETY: methods of the reader and of media types.
    unsafe {
        let current = reader
            .GetCurrentMediaType(stream())
            .map_err(|error| format!("the camera can't be set up: {}", error.message()))?;
        let (width, height) = size_of(&current).ok_or("the camera's size is not known")?;
        let (stride, bottom_up) = match current.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
            Ok(raw) => {
                let signed = raw as i32;
                (signed.unsigned_abs(), signed < 0)
            }
            Err(_) => (width, false),
        };

        Ok(Active {
            width,
            height,
            stride,
            bottom_up,
        })
    }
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
    }

    active_of(reader)
}

/// The source of the device that was asked for, or of the first, and a reader of it that converts its pictures.
fn open(request: &CameraRequest) -> Result<(SourceGuard, IMFSourceReader), String> {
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
        // Wrap immediately so any error below still calls `Shutdown()` on the activated source.
        let source = SourceGuard(source);

        settings
            .SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)
            .map_err(|error| format!("the camera can't be set up: {}", error.message()))?;

        let reader = source_reader(source.source(), &settings)?;

        Ok((source, reader))
    }
}

/// Opens the camera, reads it until `stop`, and shuts it down. What goes wrong is told to `host`.
fn capture(
    request: &CameraRequest,
    host: &EngineHost,
    stop: &AtomicBool,
    state: &Mutex<StopState>,
) {
    let _com = super::ComGuard::enter();

    if let Err(message) = functions() {
        return fail(host, message);
    }

    let (source, reader) = match open(request) {
        Ok(opened) => opened,
        Err(message) => return fail(host, message),
    };

    {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());

        if guard.stopped {
            return;
        }

        guard.source = Some(SendSource(source.source().clone()));
    }

    match choose_and_set(&reader, request) {
        Ok(active) => read(&reader, active, host, stop),
        Err(message) => {
            if !stop.load(Ordering::Acquire) {
                fail(host, message);
            }
        }
    }

    state.lock().unwrap_or_else(|e| e.into_inner()).source = None;
    drop(source);
}

fn read(reader: &IMFSourceReader, mut active: Active, host: &EngineHost, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        let mut flags = 0;
        let mut sample = None;

        // SAFETY: a method of the reader, which waits for the next picture.
        let read = unsafe {
            reader.ReadSample(stream(), 0, None, Some(&mut flags), None, Some(&mut sample))
        };

        if stop.load(Ordering::Acquire) {
            return;
        }

        if let Err(error) = read {
            return fail(host, format!("the camera stopped: {}", error.message()));
        }

        if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
            return fail(host, "the camera stopped".to_owned());
        }

        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
            match active_of(reader) {
                Ok(updated) => active = updated,
                Err(message) => return fail(host, message),
            }
        }

        if let Some(frame) = sample.and_then(|sample| frame_of(&sample, &active)) {
            host.frames().push_data(frame);
        }
    }
}

/// RAII guard that unlocks an `IMF2DBuffer` on scope exit.
struct Unlock2DGuard<'a>(&'a IMF2DBuffer);

impl Drop for Unlock2DGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: paired with a successful `Lock2D` call.
        unsafe {
            let _ = self.0.Unlock2D();
        }
    }
}

/// RAII guard that unlocks an `IMFMediaBuffer` on scope exit.
struct UnlockGuard<'a>(&'a IMFMediaBuffer);

impl Drop for UnlockGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: paired with a successful `Lock` call.
        unsafe {
            let _ = self.0.Unlock();
        }
    }
}

/// Packs an NV12 buffer into tightly packed top-down layout, reversing rows if `bottom_up` is true.
fn pack_nv12_oriented(
    data: &[u8],
    width: u32,
    height: u32,
    stride: u32,
    bottom_up: bool,
) -> Option<Vec<u8>> {
    if !bottom_up {
        return pack_frame(PixelFormat::Nv12, data, width, height, stride);
    }

    if width == 0 || height == 0 {
        return None;
    }

    let (width, height, stride) = (width as usize, height as usize, stride as usize);
    let chroma_w = width.div_ceil(2).checked_mul(2)?;
    let chroma_h = height.div_ceil(2);

    if stride < width || stride < chroma_w {
        return None;
    }

    let y_plane_bytes = height.checked_mul(stride)?;
    let uv_end = y_plane_bytes
        .checked_add((chroma_h - 1).checked_mul(stride)?)?
        .checked_add(chroma_w)?;

    if uv_end > data.len() {
        return None;
    }

    let total = height
        .checked_mul(width)?
        .checked_add(chroma_h.checked_mul(chroma_w)?)?;
    let mut out = Vec::with_capacity(total);

    for row in (0..height).rev() {
        let from = row * stride;
        out.extend_from_slice(&data[from..from + width]);
    }

    for row in (0..chroma_h).rev() {
        let from = y_plane_bytes + row * stride;
        out.extend_from_slice(&data[from..from + chroma_w]);
    }

    Some(out)
}

/// The picture of a sample, packed.
fn frame_of(sample: &IMFSample, active: &Active) -> Option<FrameData> {
    // SAFETY: methods of the sample and of its buffer, which is locked while it is read.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer().ok()?;
        let mut fallback_stride = active.stride;
        let mut fallback_bottom_up = active.bottom_up;

        // Prefer `IMF2DBuffer::Lock2D` when available so aligned row pitches are read accurately.
        if let Ok(buffer_2d) = buffer.cast::<IMF2DBuffer>() {
            let mut scanline0 = std::ptr::null_mut();
            let mut pitch = 0_i32;

            if buffer_2d.Lock2D(&mut scanline0, &mut pitch).is_ok() {
                let _unlock = Unlock2DGuard(&buffer_2d);

                if !scanline0.is_null() && pitch > 0 {
                    let pitch_u32 = pitch as u32;
                    let total_rows = (active.height as usize)
                        .checked_add((active.height as usize).div_ceil(2))?;
                    let byte_len = total_rows.checked_mul(pitch_u32 as usize)?;
                    let bytes = std::slice::from_raw_parts(scanline0, byte_len);

                    if let Some(pixels) = pack_frame(
                        PixelFormat::Nv12,
                        bytes,
                        active.width,
                        active.height,
                        pitch_u32,
                    ) {
                        return Some(FrameData {
                            format: PixelFormat::Nv12,
                            width: active.width,
                            height: active.height,
                            pixels: pixels.into(),
                            matrix: None,
                            full_range: false,
                        });
                    }
                } else if pitch < 0 {
                    // Fall through to `IMFMediaBuffer::Lock` with the exact negative pitch so the
                    // contiguous buffer start and byte length are bounds-checked.
                    fallback_stride = pitch.unsigned_abs();
                    fallback_bottom_up = true;
                }
            }
        }

        let mut data = std::ptr::null_mut();
        let mut length = 0;

        buffer.Lock(&mut data, None, Some(&mut length)).ok()?;
        let _unlock = UnlockGuard(&buffer);

        let pixels = if data.is_null() {
            None
        } else {
            let bytes = std::slice::from_raw_parts(data, length as usize);

            pack_nv12_oriented(
                bytes,
                active.width,
                active.height,
                fallback_stride,
                fallback_bottom_up,
            )
        };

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
