//! Frames in GPU memory that a producer hands over to be shown: what each system's producers give
//! (the payload of [`elg_media::GpuImageFrame`]) and the importer that turns it into a texture of
//! the renderer's device.
//!
//! The payloads are plain data, so that a producer can build one, and the checks of its fields can
//! run, without a graphics API or a device: [`VulkanOpaqueFd`] (Linux), [`IoSurfaceFrame`] (macOS)
//! and [`DxgiSharedHandle`] (Windows). The importers are behind the `system` feature, one module for
//! each graphics API, and [`backend`], which the app installs with
//! `elg_render::gpu::set_external_backend`, picks the one for the API of the renderer's adapter at run
//! time. A new importer is a module, and a line in `importers`: the one place that says which are
//! built for which targets.

use elg_media::GpuImageFrame;
#[cfg(feature = "system")]
use elg_render::display::ExternalImporter;
use elg_render::display::{GpuImageError, GpuImageFormat, GpuImageRelease, NativeFrame, ReleaseFn};
use elg_render::gpu::ExternalBackend;
use std::any::Any;
use std::sync::Arc;

mod dxgi;
mod iosurface;

#[cfg(all(feature = "system", target_os = "windows"))]
mod dx12;
#[cfg(all(feature = "system", target_os = "macos"))]
mod metal;
#[cfg(all(feature = "system", any(target_os = "macos", target_os = "windows")))]
mod shared;
#[cfg(all(feature = "system", target_os = "linux"))]
mod vulkan;

pub use dxgi::{DxgiSharedHandle, SharedFence};
pub use iosurface::{IoSurfaceFrame, SharedEvent};

/// The raw values of the Vulkan enums and flags that a payload carries, as the specification gives
/// them: this module has no Vulkan in it, and the importer checks them against its own.
mod raw {
    pub const IMAGE_CREATE_MUTABLE_FORMAT: u32 = 0x8;
    pub const IMAGE_USAGE_TRANSFER_DST: u32 = 0x2;
    pub const IMAGE_USAGE_SAMPLED: u32 = 0x4;
    /// Every usage bit of Vulkan 1.0.
    pub const IMAGE_USAGE_KNOWN: u32 = 0xff;
    pub const TILING_OPTIMAL: i32 = 0;
    pub const TILING_LINEAR: i32 = 1;
    pub const HANDLE_TYPE_OPAQUE_FD: u32 = 0x1;
    #[cfg(test)]
    pub const HANDLE_TYPE_DMA_BUF: u32 = 0x200;

    pub const LAYOUT_UNDEFINED: i32 = 0;
    pub const LAYOUT_GENERAL: i32 = 1;
    pub const LAYOUT_COLOR_ATTACHMENT_OPTIMAL: i32 = 2;
    pub const LAYOUT_SHADER_READ_ONLY_OPTIMAL: i32 = 5;
    pub const LAYOUT_TRANSFER_SRC_OPTIMAL: i32 = 6;
    pub const LAYOUT_TRANSFER_DST_OPTIMAL: i32 = 7;
    pub const LAYOUT_PREINITIALIZED: i32 = 8;
    pub const LAYOUT_PRESENT_SRC: i32 = 1_000_001_002;
    pub const LAYOUT_READ_ONLY_OPTIMAL: i32 = 1_000_314_000;
    pub const LAYOUT_ATTACHMENT_OPTIMAL: i32 = 1_000_314_001;
}

/// The memory of a Vulkan image that a producer made and exported as an opaque file descriptor,
/// with what the importer needs to make the same image on the device of the renderer.
///
/// The image is rebuilt from these fields, never from the producer's own structures: a 2D image of
/// one mip level, one layer and one sample, with exclusive sharing, in the format of the frame
/// (`R8G8B8A8_UNORM` or `B8G8R8A8_UNORM`) and with the format list of that format and its sRGB one.
/// The producer makes its image the same way.
///
/// The producer releases its ownership of the image to the external queue family with a barrier
/// that changes `old_layout` to `new_layout`, and its writes are finished when the frame is handed
/// over: either they are finished, or `producer_fence_fd` is a semaphore that the writes signal and
/// the GPU waits for before it uses the image. That semaphore is used up by the wait, so each frame
/// has one of its own, which must be signalled by a submission already made. A device that cannot
/// import it (it lacks `VK_KHR_external_semaphore_fd`, as the software adapter does) refuses the
/// frame as `Unsupported`, and a producer that waits for its own work and gives none is accepted
/// everywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VulkanOpaqueFd {
    /// The file descriptor of the memory. It stays the producer's: the importer duplicates it.
    pub memory_fd: i32,
    /// `VkImageCreateFlags`; exactly `MUTABLE_FORMAT`, which is the only flag the image gets: an
    /// image made with others (sparse, cube) has memory of another shape.
    pub image_flags: u32,
    /// `VkImageUsageFlags`; must include `SAMPLED` and `TRANSFER_DST`.
    pub image_usage: u32,
    /// `VkImageTiling`: `OPTIMAL` or `LINEAR`.
    pub image_tiling: i32,
    /// `VkExternalMemoryHandleTypeFlags` the image was made for; exactly `OPAQUE_FD`, which is
    /// what the file descriptor is imported as.
    pub external_handle_types: u32,
    pub memory_type_index: u32,
    /// The size in bytes of the allocation that was exported.
    pub allocation_size: u64,
    /// Whether the memory is a dedicated allocation of the image.
    pub dedicated_allocation: bool,
    /// `VkImageLayout` of the producer's release of ownership, from.
    pub old_layout: i32,
    /// `VkImageLayout` of the producer's release of ownership, to.
    pub new_layout: i32,
    /// A binary semaphore of `VK_SEMAPHORE_HANDLE_TYPE_OPAQUE_FD`, as a file descriptor, that the
    /// producer's writes signal; borrowed like `memory_fd`. None says that the writes are already
    /// done.
    pub producer_fence_fd: Option<i32>,
}

impl VulkanOpaqueFd {
    /// Makes the frame to publish from this payload.
    ///
    /// # Safety
    ///
    /// The fields must describe the memory that `memory_fd` is of, as the producer made it, and the
    /// image must not be written by the producer until the release has been called.
    pub unsafe fn into_frame(
        self,
        format: GpuImageFormat,
        width: u32,
        height: u32,
        token: u64,
        release: ReleaseFn,
    ) -> GpuImageFrame {
        GpuImageFrame {
            format,
            width,
            height,
            native: Box::new(self),
            token,
            release,
        }
    }
}

/// Whether `layout` is one that a colour image can be released in.
fn known_layout(layout: i32) -> bool {
    use raw::*;

    matches!(
        layout,
        LAYOUT_UNDEFINED
            | LAYOUT_GENERAL
            | LAYOUT_COLOR_ATTACHMENT_OPTIMAL
            | LAYOUT_SHADER_READ_ONLY_OPTIMAL
            | LAYOUT_TRANSFER_SRC_OPTIMAL
            | LAYOUT_TRANSFER_DST_OPTIMAL
            | LAYOUT_PREINITIALIZED
            | LAYOUT_PRESENT_SRC
            | LAYOUT_READ_ONLY_OPTIMAL
            | LAYOUT_ATTACHMENT_OPTIMAL
    )
}

impl NativeFrame for VulkanOpaqueFd {
    fn validate(&self) -> Result<(), GpuImageError> {
        let layouts = known_layout(self.old_layout)
            && known_layout(self.new_layout)
            && self.new_layout != raw::LAYOUT_UNDEFINED
            && self.new_layout != raw::LAYOUT_PREINITIALIZED;
        let flags = self.image_flags == raw::IMAGE_CREATE_MUTABLE_FORMAT;
        let wanted = raw::IMAGE_USAGE_SAMPLED | raw::IMAGE_USAGE_TRANSFER_DST;
        let usage =
            self.image_usage & wanted == wanted && self.image_usage & !raw::IMAGE_USAGE_KNOWN == 0;
        let tiling = matches!(self.image_tiling, raw::TILING_OPTIMAL | raw::TILING_LINEAR);
        let handles = self.external_handle_types == raw::HANDLE_TYPE_OPAQUE_FD;
        let fds = self.memory_fd >= 0 && self.producer_fence_fd.is_none_or(|fd| fd >= 0);

        let valid =
            layouts && flags && usage && tiling && handles && fds && self.allocation_size > 0;

        if valid {
            Ok(())
        } else {
            Err(GpuImageError::InvalidArgument)
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// What the importer says in the release of a Vulkan frame, for the producer to take its image back
/// with: the file descriptor of a semaphore to wait for (none when the renderer's reads are known
/// to be finished) and the layouts of the barrier that gives the image back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VulkanRelease {
    pub fence_fd: Option<i32>,
    pub old_layout: i32,
    pub new_layout: i32,
}

impl VulkanRelease {
    /// What a Vulkan importer added to `release`, if it was one that added it.
    pub fn of<'a>(release: &'a GpuImageRelease<'_>) -> Option<&'a VulkanRelease> {
        release.native?.downcast_ref()
    }
}

/// The backend that imports frames for this system, or none where there is nothing to import yet.
pub fn backend() -> Option<Arc<dyn ExternalBackend>> {
    #[cfg(feature = "system")]
    {
        let importers = importers();

        if importers.is_empty() {
            None
        } else {
            Some(Arc::new(ByApi { importers }))
        }
    }

    #[cfg(not(feature = "system"))]
    {
        None
    }
}

/// The importer of one graphics API, and the API that it is for.
#[cfg(feature = "system")]
type Importer = (wgpu::Backend, Box<dyn ExternalBackend>);

/// Every importer that is built for this target: one line for each graphics API.
#[cfg(feature = "system")]
fn importers() -> Vec<Importer> {
    vec![
        #[cfg(target_os = "linux")]
        (wgpu::Backend::Vulkan, Box::new(vulkan::VulkanBackend)),
        #[cfg(target_os = "macos")]
        (wgpu::Backend::Metal, Box::new(metal::MetalBackend)),
        #[cfg(target_os = "windows")]
        (wgpu::Backend::Dx12, Box::new(dx12::Dx12Backend)),
    ]
}

/// Hands each question to the importer of the API that the adapter of the renderer is of. An adapter
/// of an API with no importer is answered with none: nothing is imported for it.
#[cfg(feature = "system")]
struct ByApi {
    importers: Vec<Importer>,
}

#[cfg(feature = "system")]
impl ByApi {
    fn of(&self, api: wgpu::Backend) -> Option<&dyn ExternalBackend> {
        self.importers
            .iter()
            .find(|(of, _)| *of == api)
            .map(|(_, importer)| importer.as_ref())
    }
}

#[cfg(feature = "system")]
impl ExternalBackend for ByApi {
    fn importer_for(
        &self,
        context: &elg_render::gpu::GpuContext,
    ) -> Option<Arc<dyn ExternalImporter>> {
        self.of(context.adapter.get_info().backend)?
            .importer_for(context)
    }

    fn open_device(
        &self,
        adapter: &wgpu::Adapter,
        descriptor: &wgpu::DeviceDescriptor<'_>,
    ) -> Option<Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError>> {
        self.of(adapter.get_info().backend)?
            .open_device(adapter, descriptor)
    }

    fn device_made(&self, adapter: &wgpu::Adapter, device: &wgpu::Device) {
        if let Some(backend) = self.of(adapter.get_info().backend) {
            backend.device_made(adapter, device);
        }
    }

    fn keeps_shaders(
        &self,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        data: Option<&[u8]>,
    ) -> bool {
        self.of(adapter.get_info().backend)
            .is_some_and(|backend| backend.keeps_shaders(adapter, device, data))
    }

    fn stored_shaders(&self, adapter: &wgpu::Adapter, device: &wgpu::Device) -> Option<Vec<u8>> {
        self.of(adapter.get_info().backend)?
            .stored_shaders(adapter, device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A payload that is right in every field.
    fn payload() -> VulkanOpaqueFd {
        VulkanOpaqueFd {
            memory_fd: 5,
            image_flags: raw::IMAGE_CREATE_MUTABLE_FORMAT,
            image_usage: raw::IMAGE_USAGE_SAMPLED | raw::IMAGE_USAGE_TRANSFER_DST,
            image_tiling: raw::TILING_OPTIMAL,
            external_handle_types: raw::HANDLE_TYPE_OPAQUE_FD,
            memory_type_index: 0,
            allocation_size: 4096,
            dedicated_allocation: true,
            old_layout: raw::LAYOUT_TRANSFER_DST_OPTIMAL,
            new_layout: raw::LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            producer_fence_fd: None,
        }
    }

    #[test]
    fn a_payload_that_is_right_in_every_field_is_valid() {
        assert_eq!(payload().validate(), Ok(()));
        assert_eq!(
            VulkanOpaqueFd {
                producer_fence_fd: Some(6),
                ..payload()
            }
            .validate(),
            Ok(())
        );
    }

    #[test]
    fn a_payload_with_a_field_that_cannot_be_right_is_invalid() {
        let wrong = [
            VulkanOpaqueFd {
                memory_fd: -1,
                ..payload()
            },
            VulkanOpaqueFd {
                producer_fence_fd: Some(-1),
                ..payload()
            },
            VulkanOpaqueFd {
                allocation_size: 0,
                ..payload()
            },
            VulkanOpaqueFd {
                image_flags: 0,
                ..payload()
            },
            // Flags that give the image another shape.
            VulkanOpaqueFd {
                image_flags: raw::IMAGE_CREATE_MUTABLE_FORMAT | 0x1,
                ..payload()
            },
            // A descriptor of another kind is not imported as an opaque one.
            VulkanOpaqueFd {
                external_handle_types: raw::HANDLE_TYPE_OPAQUE_FD | raw::HANDLE_TYPE_DMA_BUF,
                ..payload()
            },
            VulkanOpaqueFd {
                image_usage: raw::IMAGE_USAGE_TRANSFER_DST,
                ..payload()
            },
            VulkanOpaqueFd {
                image_usage: payload().image_usage | 0x1_0000,
                ..payload()
            },
            VulkanOpaqueFd {
                image_tiling: 1_000_158_000,
                ..payload()
            },
            VulkanOpaqueFd {
                external_handle_types: 0,
                ..payload()
            },
            VulkanOpaqueFd {
                external_handle_types: raw::HANDLE_TYPE_OPAQUE_FD | 0x2,
                ..payload()
            },
            VulkanOpaqueFd {
                new_layout: raw::LAYOUT_UNDEFINED,
                ..payload()
            },
            VulkanOpaqueFd {
                new_layout: raw::LAYOUT_PREINITIALIZED,
                ..payload()
            },
            VulkanOpaqueFd {
                old_layout: 12345,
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

    #[test]
    fn the_release_of_a_vulkan_frame_is_read_back_and_that_of_another_is_not() {
        let told = VulkanRelease {
            fence_fd: None,
            old_layout: raw::LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            new_layout: raw::LAYOUT_GENERAL,
        };
        let release = GpuImageRelease {
            status: elg_render::display::ReleaseStatus::Ok,
            token: 1,
            native: Some(&told),
        };
        let other = GpuImageRelease {
            status: elg_render::display::ReleaseStatus::Ok,
            token: 1,
            native: Some(&7_u32),
        };
        let bare = GpuImageRelease {
            status: elg_render::display::ReleaseStatus::SyncFailed,
            token: 1,
            native: None,
        };

        assert_eq!(VulkanRelease::of(&release), Some(&told));
        assert_eq!(VulkanRelease::of(&other), None);
        assert_eq!(VulkanRelease::of(&bare), None);
    }
}
