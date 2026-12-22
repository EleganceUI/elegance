//! The payload of Windows: a shared Direct3D 12 texture and the fence that the producer's writes
//! signal, both as handles. Plain data, so that a producer can build one and the checks of its fields
//! can run without Direct3D; the importer is in `dx12`.

use elg_render::display::{GpuImageError, NativeFrame};
use std::any::Any;

/// A shared `ID3D12Fence` and the value that it reaches when the producer's writes are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedFence {
    /// The NT handle that the fence was shared as (`CreateSharedHandle`), borrowed: the importer
    /// opens it before the call that hands the frame over returns.
    pub handle: usize,
    pub value: u64,
}

/// The memory of a frame on Windows: a texture of a committed resource, shared with
/// `D3D12_HEAP_FLAG_SHARED` and `ALLOW_SIMULTANEOUS_ACCESS`, in the format of the frame
/// (`B8G8R8A8_UNORM` or `R8G8B8A8_UNORM`, not typeless), one level, one sample, left in the common state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxgiSharedHandle {
    /// The NT handle of the texture, borrowed like the fence's: the producer keeps it open until the
    /// release.
    pub texture_handle: usize,
    /// What the producer's writes signal, for the GPU to wait for before it reads the texture. None
    /// says that the writes are done already.
    pub producer_fence: Option<SharedFence>,
}

impl DxgiSharedHandle {
    /// Makes the frame to publish from this payload.
    ///
    /// # Safety
    ///
    /// The handles are live and of what the fields say, and the texture is not written by the
    /// producer until the release has been called.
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

impl NativeFrame for DxgiSharedHandle {
    fn validate(&self) -> Result<(), GpuImageError> {
        // A fence that stands at `u64::MAX` is how Direct3D 12 says that its device was removed.
        let fence = self
            .producer_fence
            .is_none_or(|fence| fence.handle != 0 && fence.value != u64::MAX);

        if self.texture_handle != 0 && fence {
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

    fn payload() -> DxgiSharedHandle {
        DxgiSharedHandle {
            texture_handle: 0x100,
            producer_fence: None,
        }
    }

    #[test]
    fn a_texture_with_or_without_a_fence_is_valid() {
        assert_eq!(payload().validate(), Ok(()));
        assert_eq!(
            DxgiSharedHandle {
                producer_fence: Some(SharedFence {
                    handle: 0x200,
                    value: 1
                }),
                ..payload()
            }
            .validate(),
            Ok(())
        );
    }

    #[test]
    fn a_missing_handle_or_a_removed_device_is_invalid() {
        let wrong = [
            DxgiSharedHandle {
                texture_handle: 0,
                ..payload()
            },
            DxgiSharedHandle {
                producer_fence: Some(SharedFence {
                    handle: 0,
                    value: 1,
                }),
                ..payload()
            },
            DxgiSharedHandle {
                producer_fence: Some(SharedFence {
                    handle: 0x200,
                    value: u64::MAX,
                }),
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
