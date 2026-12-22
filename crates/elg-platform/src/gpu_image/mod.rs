//! Frames in GPU memory that a producer hands over to be shown: what each system's producers give
//! (the payload of [`elg_media::GpuImageFrame`]) and the importer that turns it into a texture of
//! the renderer's device.
//!
//! The payloads are plain data (`payloads`), so that a producer can build one, and the checks of
//! its fields can run, without a graphics API or a device: [`VulkanOpaqueFd`] (Linux),
//! [`IoSurfaceFrame`] (macOS) and [`DxgiSharedHandle`] (Windows). The importers (`importers`) are
//! behind the `system` feature, one module for each graphics API, and [`backend`], which the app
//! installs with `elg_render::gpu::set_external_backend`, picks the one for the API of the
//! renderer's adapter at run time. A new importer is a module, and a line in `importers`: the one
//! place that says which are built for which targets.

#[cfg(feature = "system")]
mod importers;
mod payloads;

pub use payloads::{
    DxgiSharedHandle, IoSurfaceFrame, SharedEvent, SharedFence, VulkanOpaqueFd, VulkanRelease,
};

#[cfg(feature = "system")]
use elg_render::display::ExternalImporter;
use elg_render::gpu::ExternalBackend;
use std::sync::Arc;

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
        (
            wgpu::Backend::Vulkan,
            Box::new(importers::vulkan::VulkanBackend),
        ),
        #[cfg(target_os = "macos")]
        (
            wgpu::Backend::Metal,
            Box::new(importers::metal::MetalBackend),
        ),
        #[cfg(target_os = "windows")]
        (wgpu::Backend::Dx12, Box::new(importers::dx12::Dx12Backend)),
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
