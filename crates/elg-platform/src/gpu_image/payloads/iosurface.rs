//! The payload of macOS: an IOSurface that a producer drew into with Metal, and the shared event that
//! its writes signal. Plain data, so that a producer can build one and the checks of its fields can run
//! without Metal; the importer is in `metal`.

use elg_render::display::{GpuImageError, NativeFrame};
use std::any::Any;

/// A `MTLSharedEvent` and the value that it reaches when the producer's writes are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedEvent {
    /// The object (a `*mut ProtocolObject<dyn MTLSharedEvent>`), borrowed: the importer retains it
    /// while it is imported, before the call that hands the frame over returns.
    pub event: usize,
    pub value: u64,
}

/// The memory of a frame on macOS, as an `IOSurfaceRef`. The image is a 2D texture of one level in
/// the format of the frame (`BGRA8Unorm` or `RGBA8Unorm`), of the same size as the frame, that
/// `newTextureWithDescriptor:iosurface:plane:` makes from the surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IoSurfaceFrame {
    /// The `IOSurfaceRef`, borrowed like the event: the importer retains it, and the producer keeps its
    /// own reference until the release.
    pub surface: usize,
    /// What the producer's writes signal, for the GPU to wait for before it reads the surface. None
    /// says that the writes are done already.
    pub producer_event: Option<SharedEvent>,
}

impl IoSurfaceFrame {
    /// Makes the frame to publish from this payload.
    ///
    /// # Safety
    ///
    /// `surface` and the event are live objects of the kinds that the fields say, and the surface is
    /// not written by the producer until the release has been called.
    pub unsafe fn into_frame(
        self,
        format: elg_render::display::GpuImageFormat,
        width: u32,
        height: u32,
        token: u64,
        release: elg_render::display::ReleaseFn,
    ) -> elg_media::GpuImageFrame {
        elg_media::GpuImageFrame {
            format,
            width,
            height,
            native: Box::new(self),
            token,
            release,
        }
    }
}

impl NativeFrame for IoSurfaceFrame {
    fn validate(&self) -> Result<(), GpuImageError> {
        let event = self.producer_event.is_none_or(|event| event.event != 0);

        if self.surface != 0 && event {
            Ok(())
        } else {
            Err(GpuImageError::InvalidArgument)
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> IoSurfaceFrame {
        IoSurfaceFrame {
            surface: 0x1000,
            producer_event: None,
        }
    }

    #[test]
    fn a_surface_with_or_without_an_event_is_valid() {
        assert_eq!(payload().validate(), Ok(()));
        assert_eq!(
            IoSurfaceFrame {
                producer_event: Some(SharedEvent {
                    event: 0x2000,
                    value: 1
                }),
                ..payload()
            }
            .validate(),
            Ok(())
        );
    }

    #[test]
    fn a_missing_surface_or_event_is_invalid() {
        let wrong = [
            IoSurfaceFrame {
                surface: 0,
                ..payload()
            },
            IoSurfaceFrame {
                producer_event: Some(SharedEvent { event: 0, value: 1 }),
                ..payload()
            },
        ];

        for payload in wrong {
            assert_eq!(
                payload.validate(),
                Err(GpuImageError::InvalidArgument),
                "{payload:?}"
            );
        }
    }
}
