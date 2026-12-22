//! The compiled shaders of a Direct3D 12 device, which wgpu keeps no pipeline cache of, kept on disk between
//! runs through the platform's backend. Of the patched wgpu-hal (`stored_shaders`): the wgpu-hal of crates.io keeps none.
#![cfg(feature = "patched-wgpu-hal")]

use elg_geometry::{CornerRadii, Rect, Size};
use elg_paint::Color;
use elg_platform::gpu_image::backend;
use elg_render::display::{Command, RectCommand, Scene};
use elg_render::gpu::{
    GpuContext, GpuOptions, PIPELINE_CACHE_CAP, Renderer, Target, set_external_backend,
};

fn scene() -> Scene {
    let rect = RectCommand {
        rect: Rect::new(4.0, 4.0, 24.0, 24.0),
        radii: CornerRadii::all(6.0),
        fill: Color::WHITE.into(),
        border: Color::CLEAR,
        border_width: 0.0,
    };

    Scene {
        size: Size::new(32.0, 32.0),
        scale: 1.0,
        background: Color::BLACK,
        commands: vec![Command::Rect(rect)],
    }
}

/// A context of the platform's backend that keeps its pipelines in `dir`, or none where there is no
/// adapter or it is not a Direct3D 12 one.
fn dx12_context(dir: &std::path::Path) -> Option<GpuContext> {
    let mut context = match GpuContext::new(GpuOptions::from_env()) {
        Ok(context) => context,
        Err(error) => {
            assert!(
                std::env::var_os("ELG_GPU_REQUIRED").is_none(),
                "no adapter: {error}"
            );
            eprintln!("skipping: {error}");

            return None;
        }
    };

    if context.info().backend != wgpu::Backend::Dx12 {
        eprintln!("skipping: {:?} is not Direct3D 12", context.info().backend);

        return None;
    }

    context.enable_pipeline_cache(dir, PIPELINE_CACHE_CAP);

    Some(context)
}

#[test]
fn the_shaders_that_one_run_compiles_are_saved_and_read_by_the_next() {
    let dir = std::env::temp_dir().join(format!("elg-dx12-shaders-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    set_external_backend(backend());

    let Some(first) = dx12_context(&dir) else {
        set_external_backend(None);
        return;
    };

    assert_eq!(
        first.pipeline_cache_loaded_bytes(),
        0,
        "nothing on disk yet"
    );

    // The frame compiles the renderer's shaders, and saves them as it ends.
    let target = Target::offscreen(&first, 32, 32);
    Renderer::new().render(&first, &scene(), &target);

    let files: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| entries.flatten().collect())
        .unwrap_or_default();

    assert_eq!(files.len(), 1, "the shaders were saved for this adapter");
    assert_eq!(first.errors().count(), 0, "{:?}", first.errors().first());

    let expected = target.read_pixels(&first);
    drop(first);

    // The next run is given them, and draws the same with them.
    let second = dx12_context(&dir).expect("the same adapter");

    assert!(
        second.pipeline_cache_loaded_bytes() > 0,
        "the second run read the shaders of the first"
    );

    let again = Target::offscreen(&second, 32, 32);
    Renderer::new().render(&second, &scene(), &again);

    assert_eq!(again.read_pixels(&second), expected);
    assert_eq!(second.errors().count(), 0, "{:?}", second.errors().first());

    set_external_backend(None);
    let _ = std::fs::remove_dir_all(&dir);
}
