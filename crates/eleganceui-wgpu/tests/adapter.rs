//! The adapter that an app asks for its own device is the one that Elegance's renderer draws with: of the same GPU and
//! the same graphics API, which memory is shared between. On Windows wgpu tries Vulkan first, where the renderer draws
//! with DX12 and the images of the app are shared only through DX12.

use eleganceui_wgpu::wgpu;
use elg_render::gpu::{GpuContext, GpuOptions};

#[test]
fn the_adapter_an_app_asks_for_is_the_one_the_renderer_draws_with() {
    let context = match GpuContext::new(GpuOptions::from_env()) {
        Ok(context) => context,
        Err(error) => {
            assert!(
                std::env::var("ELG_GPU_REQUIRED").is_err(),
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );

            return;
        }
    };
    // As an app makes its own.
    let instance = wgpu::Instance::default();

    let asked = pollster::block_on(eleganceui_wgpu::request_adapter(&instance))
        .expect("the renderer found an adapter, so there is one")
        .get_info();

    let drawn = context.info();

    assert_eq!(
        (&asked.name, asked.backend, asked.device_type),
        (&drawn.name, drawn.backend, drawn.device_type)
    );
}
