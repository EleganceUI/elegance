//! Each construct of the blur shader, alone, in a pipeline of its own on a device of its own: the
//! software adapter of Windows loses its device somewhere in the blur, and when it has lost it the
//! adapter is gone for the rest of the process, so each probe is a test to run by its name, one
//! process for each (`cargo test --test shader_probes -- <name> --exact`).
//!
//! Every probe draws one triangle into an 8 by 8 target, waits for the GPU, and fails when the device
//! is lost or the context has counted an error.

mod common;

use common::*;
use elg_render::gpu::GpuContext;

/// The declarations of the blur shader: the same bindings, so that one layout serves every probe.
const HEADER: &str = r#"
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

struct Params {
    region: vec2f,
    direction: vec2f,
    sigma: f32,
    mode: f32,
    clamp_edges: f32,
    factor: f32,
}
@group(1) @binding(0) var<uniform> pc: Params;

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const BLUR: &str = concat!(
    include_str!("../shaders/common_erf.wgsl"),
    "\n",
    include_str!("../shaders/blur.wgsl"),
);

/// Parameters of a blur of sigma 2 over an 8 by 8 region, one direction.
const PARAMS: [f32; 8] = [8.0, 8.0, 1.0, 0.0, 2.0, 2.0, 0.0, 2.0];

fn probe(fragment: &str, entry: &str, format: wgpu::TextureFormat, whole: bool) {
    let Some(context) = context() else { return };

    run(&context, fragment, entry, format, whole);

    assert_not_lost(&context);
}

fn assert_not_lost(context: &GpuContext) {
    assert!(
        !context.errors().device_lost() && context.errors().count() == 0,
        "the device is lost: {}, {} errors, the first: {:?}",
        context.errors().device_lost(),
        context.errors().count(),
        context.errors().first()
    );
}

/// The layouts of the blur and a sampler, which every probe draws with.
struct Kit {
    image_layout: wgpu::BindGroupLayout,
    params_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
}

fn kit(device: &wgpu::Device) -> Kit {
    let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("probe image"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let params_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("probe params"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("probe"),
        bind_group_layouts: &[Some(&image_layout), Some(&params_layout)],
        immediate_size: 0,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    Kit {
        image_layout,
        params_layout,
        layout,
        sampler,
    }
}

fn pipeline(
    device: &wgpu::Device,
    kit: &Kit,
    text: &str,
    entry: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("probe"),
        source: wgpu::ShaderSource::Wgsl(text.to_owned().into()),
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("probe"),
        layout: Some(&kit.layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn texture(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("probe"),
            size: wgpu::Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Records one pass that reads `source` and writes `target` with `pipeline`.
fn step(
    context: &GpuContext,
    kit: &Kit,
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    source: &wgpu::TextureView,
    target: &wgpu::TextureView,
) {
    let device = &context.device;
    let bytes: Vec<u8> = PARAMS
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("probe params"),
        size: bytes.len() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    context.queue.write_buffer(&uniform, 0, &bytes);

    let image_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("probe image"),
        layout: &kit.image_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&kit.sampler),
            },
        ],
    });
    let params_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("probe params"),
        layout: &kit.params_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("probe"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });

    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &image_group, &[]);
    pass.set_bind_group(1, &params_group, &[]);
    pass.draw(0..3, 0..1);
}

/// Makes the pipeline of `fragment` (`entry`) from the header and the fragment, or from `fragment`
/// alone when `whole`, and draws once into a target of `format`.
fn run(
    context: &GpuContext,
    fragment: &str,
    entry: &str,
    format: wgpu::TextureFormat,
    whole: bool,
) {
    let device = &context.device;
    let text = if whole {
        fragment.to_owned()
    } else {
        format!("{HEADER}{fragment}")
    };
    let kit = kit(device);
    let pipeline = pipeline(device, &kit, &text, entry, format);
    let source = texture(device, wgpu::TextureFormat::Rgba16Float);
    let target = texture(device, format);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

    step(context, &kit, &mut encoder, &pipeline, &source, &target);

    context.queue.submit([encoder.finish()]);

    let _ = device.poll(wgpu::PollType::wait_indefinitely());
}

/// How the two steps of a blur are given to the GPU.
#[derive(Clone, Copy)]
enum Submits {
    /// Each in a command buffer of its own, submitted at once, as the renderer does.
    Separate,
    /// Both passes in one command buffer.
    One,
    /// Each submitted, and the GPU waited for between them.
    WaitBetween,
}

/// The two steps of a blur as the renderer makes them: the first reads a texture that was not drawn
/// to and writes `middle`, the second reads `middle`, which was just drawn to, and writes another.
fn two_steps(submits: Submits, middle: wgpu::TextureFormat) {
    let Some(context) = context() else { return };
    let device = &context.device;
    let kit = kit(device);
    let first = pipeline(device, &kit, BLUR, "fs_main", middle);
    let second = pipeline(device, &kit, BLUR, "fs_main", middle);
    let source = texture(device, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mid = texture(device, middle);
    let result = texture(device, middle);

    match submits {
        Submits::One => {
            let mut encoder = device.create_command_encoder(&Default::default());

            step(&context, &kit, &mut encoder, &first, &source, &mid);
            step(&context, &kit, &mut encoder, &second, &mid, &result);

            context.queue.submit([encoder.finish()]);
        }
        Submits::Separate | Submits::WaitBetween => {
            let mut encoder = device.create_command_encoder(&Default::default());

            step(&context, &kit, &mut encoder, &first, &source, &mid);

            context.queue.submit([encoder.finish()]);

            if matches!(submits, Submits::WaitBetween) {
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
            }

            let mut encoder = device.create_command_encoder(&Default::default());

            step(&context, &kit, &mut encoder, &second, &mid, &result);

            context.queue.submit([encoder.finish()]);
        }
    }

    let _ = device.poll(wgpu::PollType::wait_indefinitely());

    assert_not_lost(&context);
}

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[test]
fn a_constant_into_rgba8() {
    probe(
        "@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f { return vec4f(0.25); }",
        "fs",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        false,
    );
}

#[test]
fn a_constant_into_rgba16float() {
    probe(
        "@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f { return vec4f(0.25); }",
        "fs",
        COLOR,
        false,
    );
}

#[test]
fn a_constant_into_r16float() {
    probe(
        "@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f { return vec4f(0.25); }",
        "fs",
        wgpu::TextureFormat::R16Float,
        false,
    );
}

#[test]
fn a_texel_load_from_rgba16float() {
    probe(
        "@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f { return textureLoad(source, vec2i(p.xy), 0); }",
        "fs",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        false,
    );
}

#[test]
fn a_filtered_sample_from_rgba16float() {
    probe(
        "@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f { return textureSampleLevel(source, source_sampler, p.xy / 8.0, 0.0); }",
        "fs",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        false,
    );
}

#[test]
fn a_loop_whose_bound_is_a_uniform() {
    probe(
        "@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
            let radius = min(i32(ceil(4.0 * pc.sigma)), 64);
            var sum = 0.0;
            for (var i = 1; i <= radius; i += 2) { sum += 1.0 / f32(i); }
            return vec4f(sum);
        }",
        "fs",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        false,
    );
}

#[test]
fn the_erf_of_the_blur() {
    probe(
        "fn erf(x: f32) -> f32 {
            let a = abs(x);
            let t = 1.0 / (1.0 + 0.3275911 * a);
            let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
            return sign(x) * (1.0 - poly * exp(-a * a));
        }
        @fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f { return vec4f(erf(p.x * 0.1)); }",
        "fs",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        false,
    );
}

#[test]
fn a_sample_in_a_branch_that_depends_on_the_data() {
    probe(
        "@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
            if (p.x < pc.region.x * 0.5) {
                return textureSampleLevel(source, source_sampler, p.xy / 8.0, 0.0);
            }
            return vec4f(textureLoad(source, vec2i(p.xy), 0).r);
        }",
        "fs",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        false,
    );
}

#[test]
fn the_blur_into_rgba8() {
    probe(BLUR, "fs_main", wgpu::TextureFormat::Rgba8UnormSrgb, true);
}

#[test]
fn the_blur_into_rgba16float() {
    probe(BLUR, "fs_main", COLOR, true);
}

#[test]
fn the_downsample_into_rgba16float() {
    probe(BLUR, "fs_downsample", COLOR, true);
}

#[test]
#[should_panic(expected = "errors")]
fn a_probe_that_goes_wrong_fails() {
    probe(
        "@fragment fn fs() -> @location(0) vec4f { return missing_name; }",
        "fs",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        false,
    );
}

#[test]
fn two_blur_steps_in_separate_submits() {
    two_steps(Submits::Separate, COLOR);
}

#[test]
fn two_blur_steps_in_one_command_buffer() {
    two_steps(Submits::One, COLOR);
}

#[test]
fn two_blur_steps_with_a_wait_between() {
    two_steps(Submits::WaitBetween, COLOR);
}

#[test]
fn two_blur_steps_through_an_rgba8_middle() {
    two_steps(Submits::Separate, wgpu::TextureFormat::Rgba8UnormSrgb);
}
