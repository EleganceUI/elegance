//! Imports a frame on Windows: the shared Direct3D 12 texture of its producer, opened from its NT
//! handle on the device that wgpu made for the renderer, with no copy. The GPU waits for the
//! producer's fence when there is one, and the release is delivered once the GPU is idle again after
//! the frame was drawn.

use super::shared::{Refuses, Work, spawn};
use crate::gpu_image::DxgiSharedHandle;
use elg_render::display::{
    ExternalFrame, ExternalImporter, GpuImageError, GpuImageFormat, ImportRequest, ReleaseStatus,
};
use elg_render::gpu::{ExternalBackend, GpuContext, ImportedTexture, Retire};
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, ID3D12Fence, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
};

type Hal = wgpu::hal::api::Dx12;

/// How long the GPU is waited for to be done with a frame: past it the release says that
/// synchronization failed.
const WAIT: Duration = Duration::from_secs(2);

/// Waits for the GPU to finish what the device was given before, which includes every read of the
/// frames that were drawn.
fn idle(device: &wgpu::Device, queue: &wgpu::Queue) -> ReleaseStatus {
    // An empty submission is behind everything submitted before it on the queue.
    let Some(index) = queue.submit(std::iter::empty()) else {
        return ReleaseStatus::SyncFailed;
    };
    let wait = wgpu::PollType::Wait {
        submission_index: Some(index),
        timeout: Some(WAIT),
    };

    match device.poll(wait) {
        Ok(_) => ReleaseStatus::Ok,
        Err(_) => ReleaseStatus::SyncFailed,
    }
}

/// The shaders of the renderer compiled with FXC, as the patched wgpu-hal reads them out (`stored_shaders`, built
/// with the feature `patched-wgpu-hal`), so that no device compiles them: FXC took a second over the main one. Written by `cargo xtask dx12-shaders` on Windows,
/// and checked by the test `dx12_shaders`, which fails when a shader that they do not have is compiled. A device
/// with another compiler (DXC) finds none of them and compiles as it would.
#[cfg(feature = "patched-wgpu-hal")]
const BUILT_IN_SHADERS: &[u8] = include_bytes!("../../../assets/dx12_shaders.bin");

/// Makes the importer for the device of a context: one that imports when it is a Direct3D 12 one, and
/// answers `Unsupported` when it is not.
pub(in crate::gpu_image) struct Dx12Backend;

impl ExternalBackend for Dx12Backend {
    fn importer_for(&self, context: &GpuContext) -> Option<Arc<dyn ExternalImporter>> {
        match Dx12Importer::new(context) {
            Ok(importer) => Some(Arc::new(importer)),
            Err(error) => Some(Arc::new(Refuses(error))),
        }
    }

    #[cfg(feature = "patched-wgpu-hal")]
    fn device_made(&self, adapter: &wgpu::Adapter, device: &wgpu::Device) {
        if adapter.get_info().backend != wgpu::Backend::Dx12 {
            return;
        }

        // SAFETY: the device is only read, while the guard is held.
        if let Some(hal) = unsafe { device.as_hal::<Hal>() } {
            hal.add_stored_shaders(BUILT_IN_SHADERS);
        }
    }

    /// wgpu keeps no pipeline cache on Direct3D 12, and compiling the renderer's shaders there takes up to
    /// a second (FXC, the compiler that Windows has): the device's compiled shaders are kept instead,
    /// which wgpu-hal reads out and takes back (`stored_shaders`, `add_stored_shaders`).
    #[cfg(feature = "patched-wgpu-hal")]
    fn keeps_shaders(
        &self,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        data: Option<&[u8]>,
    ) -> bool {
        if adapter.get_info().backend != wgpu::Backend::Dx12 {
            return false;
        }

        // SAFETY: the device is only read, while the guard is held.
        let Some(hal) = (unsafe { device.as_hal::<Hal>() }) else {
            return false;
        };

        if let Some(data) = data {
            hal.add_stored_shaders(data);
        }

        true
    }

    #[cfg(feature = "patched-wgpu-hal")]
    fn stored_shaders(&self, adapter: &wgpu::Adapter, device: &wgpu::Device) -> Option<Vec<u8>> {
        if adapter.get_info().backend != wgpu::Backend::Dx12 {
            return None;
        }

        // SAFETY: the device is only read, while the guard is held.
        let hal = unsafe { device.as_hal::<Hal>() }?;
        let stored = hal.stored_shaders();

        // Avoid re-writing the embedded built-in shaders to the user's disk cache when no new
        // runtime shaders were compiled.
        if stored.as_slice() == BUILT_IN_SHADERS {
            return None;
        }

        Some(stored)
    }
}

struct Dx12Importer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    max_dimension: u32,
    generation: u64,
    retirer: Sender<Work>,
}

/// The formats of a frame: the one of the resource (never typeless), and the sRGB one that the renderer
/// reads it in.
struct Formats {
    dxgi: DXGI_FORMAT,
    wgpu: wgpu::TextureFormat,
    wgpu_srgb: wgpu::TextureFormat,
}

impl Formats {
    fn of(format: GpuImageFormat) -> Self {
        match format {
            GpuImageFormat::Rgba8 => Self {
                dxgi: DXGI_FORMAT_R8G8B8A8_UNORM,
                wgpu: wgpu::TextureFormat::Rgba8Unorm,
                wgpu_srgb: wgpu::TextureFormat::Rgba8UnormSrgb,
            },
            GpuImageFormat::Bgra8 => Self {
                dxgi: DXGI_FORMAT_B8G8R8A8_UNORM,
                wgpu: wgpu::TextureFormat::Bgra8Unorm,
                wgpu_srgb: wgpu::TextureFormat::Bgra8UnormSrgb,
            },
        }
    }
}

fn handle(value: usize) -> HANDLE {
    HANDLE(value as *mut c_void)
}

impl Dx12Importer {
    fn new(context: &GpuContext) -> Result<Self, GpuImageError> {
        if context.adapter.get_info().backend != wgpu::Backend::Dx12 {
            return Err(GpuImageError::Unsupported);
        }

        // Wrapping a fully-typed `*_UNORM` shared resource with an `*_UNORM_SRGB` view requires
        // `D3D12_FEATURE_DATA_D3D12_OPTIONS3::CastingFullyTypedFormatSupported`.
        let supports_srgb_cast = {
            // SAFETY: the device is only read while the guard is held.
            let hal = unsafe { context.device.as_hal::<Hal>() }
                .ok_or(GpuImageError::DeviceUnavailable)?;
            let mut options3 =
                windows::Win32::Graphics::Direct3D12::D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
            // SAFETY: `options3` matches `D3D12_FEATURE_D3D12_OPTIONS3` and its byte size.
            let ok = unsafe {
                hal.raw_device().CheckFeatureSupport(
                    windows::Win32::Graphics::Direct3D12::D3D12_FEATURE_D3D12_OPTIONS3,
                    std::ptr::from_mut(&mut options3).cast(),
                    std::mem::size_of_val(&options3) as u32,
                )
            }
            .is_ok();
            ok && options3.CastingFullyTypedFormatSupported.as_bool()
        };

        if !supports_srgb_cast {
            return Err(GpuImageError::Unsupported);
        }

        let retirer =
            spawn("elg-gpu-image-release").map_err(|_| GpuImageError::DeviceUnavailable)?;

        Ok(Self {
            device: context.device.clone(),
            queue: context.queue.clone(),
            max_dimension: context.device.limits().max_texture_dimension_2d,
            generation: context.generation(),
            retirer,
        })
    }

    /// The resource that `payload` shares, when it is a 2D texture of one level and one sample of the
    /// size and the format of the frame.
    fn open_texture(
        &self,
        payload: &DxgiSharedHandle,
        formats: &Formats,
        width: u32,
        height: u32,
    ) -> Result<ID3D12Resource, GpuImageError> {
        // SAFETY: the device is only read, while the guard is held.
        let hal = unsafe { self.device.as_hal::<Hal>() }.ok_or(GpuImageError::DeviceUnavailable)?;
        let mut resource: Option<ID3D12Resource> = None;

        // SAFETY: the payload says that this is the NT handle of a shared resource, which the
        // producer keeps open; opening it makes a reference of ours.
        unsafe {
            hal.raw_device()
                .OpenSharedHandle(handle(payload.texture_handle), &mut resource)
        }
        .map_err(|_| GpuImageError::ImportFailed)?;

        let resource = resource.ok_or(GpuImageError::ImportFailed)?;
        // SAFETY: the resource is a live one.
        let description = unsafe { resource.GetDesc() };
        let right = description.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
            && description.Width == u64::from(width)
            && description.Height == height
            && description.DepthOrArraySize == 1
            && description.MipLevels == 1
            && description.SampleDesc.Count == 1
            && description.Format == formats.dxgi;

        if right {
            Ok(resource)
        } else {
            Err(GpuImageError::InvalidArgument)
        }
    }

    /// The fence of the producer, opened from its handle, with the value it reaches.
    fn open_fence(
        &self,
        payload: &DxgiSharedHandle,
    ) -> Result<Option<(ID3D12Fence, u64)>, GpuImageError> {
        let Some(shared) = payload.producer_fence else {
            return Ok(None);
        };
        // SAFETY: the device is only read, while the guard is held.
        let hal = unsafe { self.device.as_hal::<Hal>() }.ok_or(GpuImageError::DeviceUnavailable)?;
        let mut fence: Option<ID3D12Fence> = None;

        // SAFETY: as for the texture: the NT handle of a shared fence, which the producer keeps open.
        unsafe {
            hal.raw_device()
                .OpenSharedHandle(handle(shared.handle), &mut fence)
        }
        .map_err(|_| GpuImageError::ImportFailed)?;

        let fence = fence.ok_or(GpuImageError::ImportFailed)?;

        Ok(Some((fence, shared.value)))
    }

    /// Wraps the resource as a texture of wgpu, and the view that reads colour as sRGB.
    fn wrap(
        &self,
        resource: ID3D12Resource,
        formats: &Formats,
        width: u32,
        height: u32,
    ) -> Result<(wgpu::Texture, wgpu::TextureView), GpuImageError> {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("gpu image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: formats.wgpu,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            texture_binding_view_dimension: None,
            view_formats: &[formats.wgpu_srgb],
        };

        // SAFETY: the resource is a 2D texture of one level and one sample, of the size and the format
        // that the arguments say (checked when it was opened).
        let hal_texture = unsafe {
            wgpu::hal::dx12::Device::texture_from_raw(
                resource,
                formats.wgpu,
                wgpu::TextureDimension::D2,
                size,
                1,
                1,
                None,
            )
        };

        let scopes = super::shared::Scopes::push(&self.device);

        // SAFETY: the texture is of this device and was made as `desc` says. It is in the common state
        // (which wgpu calls the present one), the producer having finished with it or the queue waiting
        // for its fence.
        let texture = unsafe {
            self.device.create_texture_from_hal::<Hal>(
                hal_texture,
                &desc,
                wgpu::TextureUses::PRESENT,
                true,
            )
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(formats.wgpu_srgb),
            ..Default::default()
        });

        scopes.finish()?;

        Ok((texture, view))
    }

    /// Has the next submission of the queue wait for the fence.
    fn wait_for_producer(&self, fence: Option<(ID3D12Fence, u64)>) -> Result<(), GpuImageError> {
        let Some((fence, value)) = fence else {
            return Ok(());
        };
        // SAFETY: the queue is only read, while the guard is held.
        let queue =
            unsafe { self.queue.as_hal::<Hal>() }.ok_or(GpuImageError::DeviceUnavailable)?;

        queue.add_wait_fence(fence, value);

        Ok(())
    }

    /// What is done when the frame is let go of: the job goes to the thread that waits for the GPU and
    /// then gives the frame back, which keeps the texture alive until then.
    fn retire_with(&self, texture: wgpu::Texture) -> Retire {
        let device = self.device.clone();
        let queue = self.queue.clone();
        let sender = self.retirer.clone();

        Box::new(move |release| {
            let work: Work = Box::new(move || {
                let status = idle(&device, &queue);

                release.deliver(status, None);

                // Only now may wgpu let go of the resource.
                drop(texture);
            });

            // A thread that is gone drops the work, and with it the delivery, which says that
            // synchronization failed.
            let _ = sender.send(work);
        })
    }
}

impl ExternalImporter for Dx12Importer {
    fn import(&self, request: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        let payload = request
            .native
            .as_any()
            .downcast_ref::<DxgiSharedHandle>()
            .ok_or(GpuImageError::Unsupported)?;

        request.native.validate()?;

        let (width, height) = (request.width, request.height);

        if width == 0 || height == 0 || width > self.max_dimension || height > self.max_dimension {
            return Err(GpuImageError::InvalidArgument);
        }

        let formats = Formats::of(request.format);
        let resource = self.open_texture(payload, &formats, width, height)?;
        let fence = self.open_fence(payload)?;
        let (texture, view) = self.wrap(resource, &formats, width, height)?;

        // The last step that can fail: a frame that is refused leaves the queue as it is.
        self.wait_for_producer(fence)?;

        let retire = self.retire_with(texture.clone());
        let imported = ImportedTexture::new(self.generation, texture, view, retire);

        Ok(Box::new(imported))
    }
}
