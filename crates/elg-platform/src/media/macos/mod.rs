//! macOS: cameras and video through AVFoundation, called through the runtime of Objective-C (the frameworks are
//! linked here and their classes looked up by name), with the few functions of CoreMedia and CoreVideo that the
//! pictures are read with declared here.

mod camera;
mod video;

use super::nv12::pack_nv12;
use elg_media::{CameraDevice, CameraEngine, CameraRequest, EngineHost, MediaBackend, VideoEngine};
use elg_render::display::{FrameData, PixelFormat};
use objc2::encode::{Encode, Encoding, RefEncode};
use objc2_foundation::NSString;
use std::ffi::c_void;

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    /// `AVMediaTypeVideo`, the type of the media of a camera.
    pub(super) static AVMediaTypeVideo: &'static NSString;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMTimeGetSeconds(time: CMTime) -> f64;
    fn CMTimeMakeWithSeconds(seconds: f64, timescale: i32) -> CMTime;
    fn CMSampleBufferGetImageBuffer(buffer: *mut CMSampleBuffer) -> *mut CVBuffer;
    fn CMVideoFormatDescriptionGetDimensions(
        description: *mut CMFormatDescription,
    ) -> CMVideoDimensions;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: &'static NSString;
    fn CVPixelBufferLockBaseAddress(buffer: *mut CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: *mut CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferGetPixelFormatType(buffer: *mut CVBuffer) -> u32;
    fn CVPixelBufferGetWidth(buffer: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetHeight(buffer: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetPlaneCount(buffer: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetBaseAddressOfPlane(buffer: *mut CVBuffer, plane: usize) -> *mut c_void;
    fn CVPixelBufferGetBytesPerRowOfPlane(buffer: *mut CVBuffer, plane: usize) -> usize;
    fn CVPixelBufferGetHeightOfPlane(buffer: *mut CVBuffer, plane: usize) -> usize;
    pub(super) fn CVPixelBufferRelease(buffer: *mut CVBuffer);
}

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {
    /// The host's clock, in seconds, that a video output gives the time of its item for.
    pub(super) fn CACurrentMediaTime() -> f64;
}

/// `kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange`: NV12 in the range of video.
const NV12_VIDEO_RANGE: u32 = u32::from_be_bytes(*b"420v");
/// `kCVPixelFormatType_420YpCbCr8BiPlanarFullRange`.
const NV12_FULL_RANGE: u32 = u32::from_be_bytes(*b"420f");
/// `kCVPixelBufferLock_ReadOnly`.
const READ_ONLY: u64 = 1;

/// A time of CoreMedia: `value / timescale` seconds.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

// SAFETY: the layout and the encoding of CoreMedia's `CMTime`, a struct without a name.
unsafe impl Encode for CMTime {
    const ENCODING: Encoding = Encoding::Struct(
        "?",
        &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING],
    );
}

// SAFETY: as above, behind a pointer.
unsafe impl RefEncode for CMTime {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

impl CMTime {
    pub(super) const ZERO: Self = Self {
        value: 0,
        timescale: 1,
        // kCMTimeFlags_Valid.
        flags: 1,
        epoch: 0,
    };

    pub(super) fn from_seconds(seconds: f64) -> Self {
        // SAFETY: a function of CoreMedia that takes and gives values.
        unsafe { CMTimeMakeWithSeconds(seconds, 600) }
    }

    /// The time in seconds; none for one that is not a number of seconds (invalid, indefinite or infinite).
    pub(super) fn seconds(self) -> Option<f64> {
        // SAFETY: as above.
        let seconds = unsafe { CMTimeGetSeconds(self) };

        seconds.is_finite().then_some(seconds)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CMVideoDimensions {
    width: i32,
    height: i32,
}

/// Declares an opaque type of CoreMedia or CoreVideo, which is passed by pointer with the encoding of its struct.
macro_rules! opaque {
    ($name:ident, $encoded:literal) => {
        #[repr(C)]
        pub(super) struct $name {
            _opaque: [u8; 0],
        }

        // SAFETY: the type is only behind a pointer, which the framework's headers name by this struct.
        unsafe impl RefEncode for $name {
            const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct($encoded, &[]));
        }
    };
}

opaque!(CVBuffer, "__CVBuffer");
opaque!(CMSampleBuffer, "opaqueCMSampleBuffer");
opaque!(CMFormatDescription, "opaqueCMFormatDescription");

/// The width and the height of a format of a camera.
pub(super) fn dimensions_of(description: *mut CMFormatDescription) -> Option<(u32, u32)> {
    if description.is_null() {
        return None;
    }

    // SAFETY: a format description of a video that the framework gave.
    let dimensions = unsafe { CMVideoFormatDescriptionGetDimensions(description) };

    Some((
        u32::try_from(dimensions.width).ok()?,
        u32::try_from(dimensions.height).ok()?,
    ))
}

/// The picture of a sample of a camera.
pub(super) fn frame_of_sample(sample: *mut CMSampleBuffer) -> Option<FrameData> {
    if sample.is_null() {
        return None;
    }

    // SAFETY: a sample that the framework gave, which holds its picture while it is in hand.
    frame_of(unsafe { CMSampleBufferGetImageBuffer(sample) })
}

/// The picture of a pixel buffer of NV12, packed; none for one of another format.
pub(super) fn frame_of(buffer: *mut CVBuffer) -> Option<FrameData> {
    if buffer.is_null() {
        return None;
    }

    // SAFETY: a pixel buffer that the framework gave, which is locked while its planes are read and is not changed
    // meanwhile (it is locked to be read only).
    unsafe {
        let format = CVPixelBufferGetPixelFormatType(buffer);

        if !matches!(format, NV12_VIDEO_RANGE | NV12_FULL_RANGE)
            || CVPixelBufferGetPlaneCount(buffer) != 2
        {
            return None;
        }

        if CVPixelBufferLockBaseAddress(buffer, READ_ONLY) != 0 {
            return None;
        }

        let packed = pack_planes(buffer);

        CVPixelBufferUnlockBaseAddress(buffer, READ_ONLY);

        let (width, height, pixels) = packed?;

        Some(FrameData {
            format: PixelFormat::Nv12,
            width,
            height,
            pixels: pixels.into(),
            matrix: None,
            full_range: format == NV12_FULL_RANGE,
        })
    }
}

/// The two planes of a locked pixel buffer of NV12, packed.
///
/// # Safety
///
/// The buffer is a pixel buffer with two planes, and its base address is locked.
unsafe fn pack_planes(buffer: *mut CVBuffer) -> Option<(u32, u32, Vec<u8>)> {
    // SAFETY: what the caller says; each plane is `bytes per row` times its height long.
    let plane = |index: usize| unsafe {
        let base = CVPixelBufferGetBaseAddressOfPlane(buffer, index) as *const u8;
        let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, index);
        let rows = CVPixelBufferGetHeightOfPlane(buffer, index);
        let length = stride.checked_mul(rows)?;

        (!base.is_null()).then(|| (std::slice::from_raw_parts(base, length), stride))
    };
    // SAFETY: as above.
    let (width, height) = unsafe {
        (
            CVPixelBufferGetWidth(buffer),
            CVPixelBufferGetHeight(buffer),
        )
    };
    let (luma, luma_stride) = plane(0)?;
    let (chroma, chroma_stride) = plane(1)?;
    let pixels = pack_nv12(luma, luma_stride, chroma, chroma_stride, width, height)?;

    Some((
        u32::try_from(width).ok()?,
        u32::try_from(height).ok()?,
        pixels,
    ))
}

/// The settings of an output of pictures that asks for NV12 in the range of video.
pub(super) fn nv12_settings()
-> objc2::rc::Retained<objc2_foundation::NSDictionary<NSString, objc2_foundation::NSNumber>> {
    let format = objc2_foundation::NSNumber::new_u32(NV12_VIDEO_RANGE);

    // SAFETY: a constant of CoreVideo, an NSString that lives as long as the program.
    let key = unsafe { kCVPixelBufferPixelFormatTypeKey };

    objc2_foundation::NSDictionary::from_slices(&[key], &[&*format])
}

/// What this system gives for media.
pub struct MacMedia;

impl MediaBackend for MacMedia {
    fn cameras(&self) -> Vec<CameraDevice> {
        camera::cameras()
    }

    fn open_camera(
        &self,
        request: &CameraRequest,
        host: EngineHost,
    ) -> Result<Box<dyn CameraEngine>, String> {
        Ok(Box::new(camera::AvCamera::new(request.clone(), host)))
    }

    fn open_video(&self, source: &str, host: EngineHost) -> Result<Box<dyn VideoEngine>, String> {
        Ok(Box::new(video::AvVideo::open(source, host)?))
    }
}
