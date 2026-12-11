//! Can the context get a device, clear a texture and read it back?

use elg_render::gpu::{Effects, EffectsSetting, GpuContext, GpuOptions, Target};

fn context(options: GpuOptions) -> Option<GpuContext> {
    match GpuContext::new(options) {
        Ok(context) => Some(context),
        Err(error) => {
            assert!(
                std::env::var("ELG_GPU_REQUIRED").is_err(),
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");
            None
        }
    }
}

fn clear(context: &GpuContext, target: &Target, color: wgpu::Color) {
    let mut encoder = context
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &target.view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(color),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
    context.queue.submit([encoder.finish()]);
}

#[test]
fn clearing_through_the_srgb_view_encodes_the_colour_and_reads_back_whole_rows() {
    let Some(context) = context(GpuOptions::default()) else {
        return;
    };
    eprintln!("adapter: {:?}", context.info());
    // 5 pixels wide: a row is 20 bytes, so readback must strip the copy alignment padding.
    let target = Target::offscreen(&context, 5, 3);
    clear(
        &context,
        &target,
        wgpu::Color {
            r: 0.214041,
            g: 1.0,
            b: 0.0,
            a: 1.0,
        },
    );
    let pixels = target.read_pixels(&context);
    assert_eq!(pixels.len(), 5 * 3 * 4);
    // Linear 0.214 encodes to sRGB 0.5, which is 127 or 128.
    assert!(matches!(pixels[0], 127 | 128), "red was {}", pixels[0]);
    assert_eq!(&pixels[1..4], &[255, 0, 255]);
    assert_eq!(&pixels[pixels.len() - 4..], &[pixels[0], 255, 0, 255]);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn the_effects_setting_resolves_against_the_adapter() {
    let Some(software) = context(GpuOptions {
        prefer_software: true,
        ..GpuOptions::default()
    }) else {
        return;
    };
    let auto_effects = software.effects();
    if software.kind() == elg_render::gpu::AdapterKind::Cpu {
        assert_eq!(
            auto_effects,
            Effects::Fewer,
            "a CPU adapter draws fewer effects by default"
        );
    }
    let Some(forced) = context(GpuOptions {
        prefer_software: true,
        effects: EffectsSetting::Full,
    }) else {
        return;
    };
    assert_eq!(forced.effects(), Effects::Full);
}
