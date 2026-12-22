//! Imports a frame on macOS: the IOSurface that its producer drew into becomes a Metal texture of the
//! device that wgpu made for the renderer, with no copy. The GPU waits for the producer's shared event
//! when there is one, and the release is delivered once the GPU is idle again after the frame was drawn.

use super::shared::{Refuses, Work, spawn};
use crate::gpu_image::IoSurfaceFrame;
use elg_render::display::{
    ExternalFrame, ExternalImporter, GpuImageError, GpuImageFormat, ImportRequest,
};
use elg_render::gpu::{ExternalBackend, GpuContext, ImportedTexture, Retire};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CFRetained;
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLSharedEvent, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureType, MTLTextureUsage,
};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::mpsc::Sender;

type Hal = wgpu::hal::api::Metal;

/// Makes the importer for the device of a context: one that imports when it is a Metal one, and
/// answers `Unsupported` when it is not.
pub(in crate::gpu_image) struct MetalBackend;

impl ExternalBackend for MetalBackend {
    fn importer_for(&self, context: &GpuContext) -> Option<Arc<dyn ExternalImporter>> {
        match MetalImporter::new(context) {
            Ok(importer) => Some(Arc::new(importer)),
            Err(error) => Some(Arc::new(Refuses(error))),
        }
    }
}

struct MetalImporter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    max_dimension: u32,
    generation: u64,
    retirer: Sender<Work>,
}

/// The formats of a frame: the one of the texture, and the sRGB one that the renderer reads it in.
struct Formats {
    metal: MTLPixelFormat,
    wgpu: wgpu::TextureFormat,
    wgpu_srgb: wgpu::TextureFormat,
}

impl Formats {
    fn of(format: GpuImageFormat) -> Self {
        match format {
            GpuImageFormat::Rgba8 => Self {
                metal: MTLPixelFormat::RGBA8Unorm,
                wgpu: wgpu::TextureFormat::Rgba8Unorm,
                wgpu_srgb: wgpu::TextureFormat::Rgba8UnormSrgb,
            },
            GpuImageFormat::Bgra8 => Self {
                metal: MTLPixelFormat::BGRA8Unorm,
                wgpu: wgpu::TextureFormat::Bgra8Unorm,
                wgpu_srgb: wgpu::TextureFormat::Bgra8UnormSrgb,
            },
        }
    }
}

impl MetalImporter {
    fn new(context: &GpuContext) -> Result<Self, GpuImageError> {
        if context.adapter.get_info().backend != wgpu::Backend::Metal {
            return Err(GpuImageError::Unsupported);
        }

        // Strict event sync ensures `add_wait_event` orders the producer's shared event before
        // subsequent renderer draws instead of letting Metal overlap the wait command buffer.
        {
            // SAFETY: the queue is only accessed while the guard is held.
            let queue =
                unsafe { context.queue.as_hal::<Hal>() }.ok_or(GpuImageError::DeviceUnavailable)?;

            queue
                .enable_strict_event_sync()
                .map_err(|_| GpuImageError::DeviceUnavailable)?;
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

    /// The Metal texture over the memory of `surface`.
    fn metal_texture(
        &self,
        surface: &IOSurfaceRef,
        formats: &Formats,
        width: u32,
        height: u32,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>, GpuImageError> {
        // SAFETY: the device is only read, while the guard is held.
        let hal = unsafe { self.device.as_hal::<Hal>() }.ok_or(GpuImageError::DeviceUnavailable)?;
        let descriptor = MTLTextureDescriptor::new();

        descriptor.setTextureType(MTLTextureType::Type2D);
        descriptor.setPixelFormat(formats.metal);
        // SAFETY: the size is not zero, and is checked against the limit of the device.
        unsafe {
            descriptor.setWidth(width as usize);
            descriptor.setHeight(height as usize);
        }
        descriptor.setStorageMode(MTLStorageMode::Shared);
        descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::PixelFormatView);

        hal.raw_device()
            .newTextureWithDescriptor_iosurface_plane(&descriptor, surface, 0)
            .ok_or(GpuImageError::ImportFailed)
    }

    /// Wraps the Metal texture as a texture of wgpu, and the view that reads colour as sRGB.
    fn wrap(
        &self,
        texture: Retained<ProtocolObject<dyn MTLTexture>>,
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

        // SAFETY: the texture is a 2D one of one level and one sample, of the size and the format that
        // the descriptor says.
        let hal_texture = unsafe {
            wgpu::hal::metal::Device::texture_from_raw(
                texture,
                formats.wgpu,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                None,
            )
        };

        let scopes = super::shared::Scopes::push(&self.device);

        // SAFETY: the texture is of this device and was made as `desc` says. Its contents are the
        // producer's, who finished them (or whose event the queue waits for), so they are initialized
        // and in the state that sampling needs.
        let texture = unsafe {
            self.device.create_texture_from_hal::<Hal>(
                hal_texture,
                &desc,
                wgpu::TextureUses::RESOURCE,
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

    /// Has the next submission of the queue wait for `payload`'s event, if there is one.
    fn wait_for_producer(&self, payload: &IoSurfaceFrame) -> Result<(), GpuImageError> {
        let Some(shared) = payload.producer_event else {
            return Ok(());
        };
        let pointer = shared.event as *mut ProtocolObject<dyn MTLSharedEvent>;

        // SAFETY: the payload says that this is a live shared event, which the producer keeps.
        let event = unsafe { Retained::retain(pointer) }.ok_or(GpuImageError::InvalidArgument)?;
        // SAFETY: the queue is only read, while the guard is held.
        let queue =
            unsafe { self.queue.as_hal::<Hal>() }.ok_or(GpuImageError::DeviceUnavailable)?;

        queue.add_wait_event(event, shared.value);

        Ok(())
    }

    /// What is done when the frame is let go of: the job goes to the thread that waits for already
    /// submitted GPU work (without submitting an extra empty command buffer that would race with
    /// Metal's strict event sync) and then gives the frame back, keeping the texture alive until
    /// then.
    fn retire_with(&self, texture: wgpu::Texture) -> Retire {
        let device = self.device.clone();
        let sender = self.retirer.clone();

        Box::new(move |release| {
            let work: Work = Box::new(move || {
                let wait = wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(2)),
                };
                let status = match device.poll(wait) {
                    Ok(_) => elg_render::display::ReleaseStatus::Ok,
                    Err(_) => elg_render::display::ReleaseStatus::SyncFailed,
                };

                release.deliver(status, None);

                // Only now may wgpu free the texture, which holds the surface.
                drop(texture);
            });

            // A thread that is gone drops the work, and with it the delivery, which says that
            // synchronization failed.
            let _ = sender.send(work);
        })
    }
}

impl ExternalImporter for MetalImporter {
    fn import(&self, request: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        let payload = request
            .native
            .as_any()
            .downcast_ref::<IoSurfaceFrame>()
            .ok_or(GpuImageError::Unsupported)?;

        request.native.validate()?;

        let (width, height) = (request.width, request.height);

        if width == 0 || height == 0 || width > self.max_dimension || height > self.max_dimension {
            return Err(GpuImageError::InvalidArgument);
        }

        let pointer = NonNull::new(payload.surface as *mut IOSurfaceRef)
            .ok_or(GpuImageError::InvalidArgument)?;
        // SAFETY: the payload says that this is a live surface, which the producer keeps.
        let surface = unsafe { CFRetained::retain(pointer) };

        if surface.width() != width as usize || surface.height() != height as usize {
            return Err(GpuImageError::InvalidArgument);
        }

        let formats = Formats::of(request.format);
        let metal = self.metal_texture(&surface, &formats, width, height)?;
        let (texture, view) = self.wrap(metal, &formats, width, height)?;

        // The last step that can fail: a frame that is refused leaves the queue as it is.
        self.wait_for_producer(payload)?;

        let retire = self.retire_with(texture.clone());
        let imported = ImportedTexture::new(self.generation, texture, view, retire);

        Ok(Box::new(imported))
    }
}
