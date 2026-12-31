//! Imports a frame on macOS: the IOSurface that its producer drew into becomes a Metal texture of the
//! device that wgpu made for the renderer, with no copy. The GPU waits for the producer's shared event
//! when there is one, and the release is delivered once the GPU is idle again after the frame was drawn.

use super::shared::{
    Refuses, Scopes, Work, check_extent, spawn, srgb_view, texture_descriptor, wgpu_formats,
};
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
use std::collections::VecDeque;
use std::ptr::NonNull;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

type Hal = wgpu::hal::api::Metal;
type Event = Retained<ProtocolObject<dyn MTLSharedEvent>>;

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
    importing: Mutex<()>,
    waits: Arc<Waits>,
}

/// The events of producers that the queue waits for, each kept until the GPU is past its wait.
///
/// The queue encodes a wait into a command buffer that does not retain the event, and does so with the
/// next submission, which may come after the frame was given back and its producer freed the event. A
/// wait for an event that is gone never ends: Metal times out, and after a few times macOS refuses
/// everything that the process submits.
struct Waits {
    /// Signalled by the queue with the numbers of the marks.
    passed: Event,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    /// The last mark: a signal of `passed` with this number, staged for the next submission.
    mark: u64,
    /// In the order they were staged in.
    waits: VecDeque<Wait>,
}

struct Wait {
    event: Event,
    value: u64,
    /// The mark that says that the wait is over.
    over: u64,
}

// SAFETY: a shared event may be used from any thread, which is what it is for.
unsafe impl Send for Waits {}
// SAFETY: as above, and what changes is behind the mutex.
unsafe impl Sync for Waits {}

impl Waits {
    fn new(passed: Event) -> Self {
        Self {
            passed,
            kept: Mutex::default(),
        }
    }

    /// Has the next submission of `queue` wait until `event` has `value`.
    fn stage(&self, queue: &wgpu::hal::metal::Queue, event: Event, value: u64) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());

        queue.add_wait_event(event.clone(), value);

        // The mark alone does not say that the wait is over. A submission takes the waits as it begins and
        // the signals as it ends, so one that is under way may take the mark and leave the wait to the
        // next. The mark after it is in another submission, which began when this wait was staged.
        let over = self.mark(queue, &mut kept) + 1;

        // An event that is signalled for frame after frame is kept once, for its last wait.
        kept.waits.retain(|wait| wait.event != event);
        kept.waits.push_back(Wait { event, value, over });
        self.let_go(&mut kept);
    }

    /// Lets go of the events that the GPU is past.
    fn collect(&self, queue: &wgpu::hal::metal::Queue) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());

        self.let_go(&mut kept);

        if !kept.waits.is_empty() {
            self.mark(queue, &mut kept);
        }
    }

    /// Stages a mark for the next submission, and says its number: that of the one before while no
    /// submission has taken it, so that two marks are never in the same submission.
    fn mark(&self, queue: &wgpu::hal::metal::Queue, kept: &mut Kept) -> u64 {
        if !queue.remove_signal_event(&self.passed) {
            kept.mark += 1;
        }

        queue.add_signal_event(self.passed.clone(), kept.mark);

        kept.mark
    }

    /// In the order of the waits: one that still waits holds up those after it.
    fn let_go(&self, kept: &mut Kept) {
        let passed = self.passed.signaledValue();

        while let Some(first) = kept.waits.front()
            && first.over <= passed
            && first.event.signaledValue() >= first.value
        {
            kept.waits.pop_front();
        }
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        let mut kept = std::mem::take(self.kept.get_mut().unwrap_or_else(|e| e.into_inner()));

        self.let_go(&mut kept);

        // The queue may still wait for these, or signal the last mark: they are never released.
        std::mem::forget(kept.waits);

        if self.passed.signaledValue() < kept.mark {
            std::mem::forget(self.passed.clone());
        }
    }
}

/// The formats of a frame: the one of the texture, and the sRGB one that the renderer reads it in.
struct Formats {
    metal: MTLPixelFormat,
    wgpu: wgpu::TextureFormat,
    wgpu_srgb: wgpu::TextureFormat,
}

impl Formats {
    fn of(format: GpuImageFormat) -> Self {
        let (wgpu, wgpu_srgb) = wgpu_formats(format);
        let metal = match format {
            GpuImageFormat::Rgba8 => MTLPixelFormat::RGBA8Unorm,
            GpuImageFormat::Bgra8 => MTLPixelFormat::BGRA8Unorm,
        };

        Self {
            metal,
            wgpu,
            wgpu_srgb,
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

        let passed = {
            // SAFETY: the device is only read, while the guard is held.
            let device = unsafe { context.device.as_hal::<Hal>() }
                .ok_or(GpuImageError::DeviceUnavailable)?;

            device
                .raw_device()
                .newSharedEvent()
                .ok_or(GpuImageError::DeviceUnavailable)?
        };
        let retirer =
            spawn("elg-gpu-image-release").map_err(|_| GpuImageError::DeviceUnavailable)?;

        Ok(Self {
            device: context.device.clone(),
            queue: context.queue.clone(),
            max_dimension: context.device.limits().max_texture_dimension_2d,
            generation: context.generation(),
            retirer,
            importing: Mutex::new(()),
            waits: Arc::new(Waits::new(passed)),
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
        size: wgpu::Extent3d,
    ) -> Result<(wgpu::Texture, wgpu::TextureView), GpuImageError> {
        let view_formats = [formats.wgpu_srgb];
        let desc = texture_descriptor(size, formats.wgpu, &view_formats);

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
                    width: size.width,
                    height: size.height,
                    depth: 1,
                },
                None,
            )
        };

        let scopes = Scopes::push(&self.device, &self.importing);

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
        let view = srgb_view(&texture, formats.wgpu_srgb);

        scopes.finish()?;

        Ok((texture, view))
    }

    /// Has the next submission of the queue wait for `payload`'s event, if there is one.
    fn wait_for_producer(&self, payload: &IoSurfaceFrame) -> Result<(), GpuImageError> {
        let Some(shared) = payload.producer_event else {
            return Ok(());
        };
        let pointer = shared.event as *mut ProtocolObject<dyn MTLSharedEvent>;

        // SAFETY: the payload says that this is a live shared event, which the producer keeps until the
        // frame is released.
        let event = unsafe { Retained::retain(pointer) }.ok_or(GpuImageError::InvalidArgument)?;
        // SAFETY: the queue is only read, while the guard is held.
        let queue =
            unsafe { self.queue.as_hal::<Hal>() }.ok_or(GpuImageError::DeviceUnavailable)?;

        self.waits.stage(&queue, event, shared.value);

        Ok(())
    }

    /// What is done when the frame is let go of: the job goes to the thread that waits for already
    /// submitted GPU work (without submitting an extra empty command buffer that would race with
    /// Metal's strict event sync) and then gives the frame back, keeping the texture alive until
    /// then.
    fn retire_with(&self, texture: wgpu::Texture) -> Retire {
        let device = self.device.clone();
        let queue = self.queue.clone();
        let sender = self.retirer.clone();
        let waits = self.waits.clone();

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

                // SAFETY: the queue is only read, while the guard is held.
                if let Some(queue) = unsafe { queue.as_hal::<Hal>() } {
                    waits.collect(&queue);
                }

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

        let size = check_extent(request.width, request.height, self.max_dimension)?;
        let pointer = NonNull::new(payload.surface as *mut IOSurfaceRef)
            .ok_or(GpuImageError::InvalidArgument)?;
        // SAFETY: the payload says that this is a live surface, which the producer keeps.
        let surface = unsafe { CFRetained::retain(pointer) };

        if surface.width() != size.width as usize || surface.height() != size.height as usize {
            return Err(GpuImageError::InvalidArgument);
        }

        let formats = Formats::of(request.format);
        let metal = self.metal_texture(&surface, &formats, size.width, size.height)?;
        let (texture, view) = self.wrap(metal, &formats, size)?;

        // The last step that can fail: a frame that is refused leaves the queue as it is.
        self.wait_for_producer(payload)?;

        let retire = self.retire_with(texture.clone());
        let imported = ImportedTexture::new(self.generation, texture, view, retire);

        Ok(Box::new(imported))
    }
}
