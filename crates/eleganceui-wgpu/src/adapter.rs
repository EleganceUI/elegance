//! The adapter that a bridge has to be opened on.

use crate::Error;

/// The adapter that Elegance's renderer draws with, which a bridge has to share memory with: the
/// software adapter when `ELG_GPU_SOFTWARE=1` (as in the tests and on a virtual display), otherwise
/// the one the renderer chooses (`elg_render::gpu::best_adapter`: a GPU of its own first, and of one
/// GPU the graphics API of the system, DX12 on Windows where the driver has Vulkan too), and where
/// that finds none, the one that the instance prefers for performance.
///
/// Memory is shared only between devices of one physical GPU, so an app that makes its own instance
/// asks it for the adapter here and not for any.
pub async fn request_adapter(instance: &wgpu::Instance) -> Result<wgpu::Adapter, Error> {
    if std::env::var("ELG_GPU_SOFTWARE").is_ok_and(|value| value == "1") {
        let software = instance
            .enumerate_adapters(wgpu::Backends::all())
            .await
            .into_iter()
            .find(|adapter| adapter.get_info().device_type == wgpu::DeviceType::Cpu);

        if let Some(adapter) = software {
            return Ok(adapter);
        }
    }

    if let Some(adapter) = elg_render::gpu::best_adapter(instance, None).await {
        return Ok(adapter);
    }

    let options = wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    };

    instance
        .request_adapter(&options)
        .await
        .map_err(|error| Error::Device(format!("no graphics adapter: {error}")))
}
