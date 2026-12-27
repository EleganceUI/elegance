//! Gaussian blur: a separable pass in each direction, run at lower resolution for wide blurs.

use crate::gpu::helpers::ViewBindGroupCache;
use crate::gpu::{GpuContext, TexturePool};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;

/// The widest sigma, in texels, one pass handles; wider blurs are downsampled first, so the cost
/// per pixel does not grow with the radius.
const MAX_SIGMA_TEXELS: f32 = 12.0;

/// What the blur writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channels {
    /// All four colour channels (layers and backdrops): `Rgba16Float`.
    Color,
    /// The alpha of the source, into one channel (shadows): `R16Float`.
    Alpha,
    /// One minus the alpha of the source, into one channel (inner shadows): `R16Float`.
    InverseAlpha,
}

impl Channels {
    fn format(self) -> wgpu::TextureFormat {
        match self {
            Channels::Color => wgpu::TextureFormat::Rgba16Float,
            Channels::Alpha | Channels::InverseAlpha => wgpu::TextureFormat::R16Float,
        }
    }

    fn mode(self) -> f32 {
        match self {
            Channels::Color => 2.0,
            Channels::Alpha => 0.0,
            Channels::InverseAlpha => 3.0,
        }
    }
}

/// How many source texels make one texel of the blurred image: the smallest whole number that
/// brings sigma within what one pass handles.
pub fn downsample_factor(sigma: f32) -> u32 {
    if sigma.is_nan() || sigma <= MAX_SIGMA_TEXELS {
        1
    } else {
        (sigma / MAX_SIGMA_TEXELS).ceil().min(1024.0) as u32
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    region: [f32; 2],
    direction: [f32; 2],
    sigma: f32,
    mode: f32,
    clamp_edges: f32,
    factor: f32,
}

/// How many source-texture bind groups `Blur` caches across frames before evicting the oldest.
const CACHED_BLUR_SOURCES: usize = 32;

/// The blur pipelines, created as blurs need them.
#[derive(Default)]
pub struct Blur {
    shared: Option<Shared>,
    pipelines: HashMap<(wgpu::TextureFormat, bool), wgpu::RenderPipeline>,
    /// Reusable uniform buffer + bind group slots written per blur step within one submission,
    /// avoiding per-step `create_buffer` / `create_bind_group` churn in DX12/Vulkan drivers.
    params_slots: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    params_cursor: usize,
    /// Cached bind groups for pooled source texture views, stamped with the last frame used.
    source_groups: ViewBindGroupCache,
    frame: u64,
    generation: u64,
}

struct Shared {
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    params_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

/// A blurred image, with the size it has and how many source texels each of its texels covers.
pub struct Blurred {
    /// The image.
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// Its size in texels.
    pub size: (u32, u32),
    /// Source pixels per texel, each way.
    pub factor: u32,
}

impl Blur {
    /// Resets the per-submission uniform slot cursor once the recorded commands have been submitted.
    pub(crate) fn end_submission(&mut self) {
        self.params_cursor = 0;
    }

    /// Drops cached source bind groups that have not been used in recent frames so evicted pooled
    /// textures are released promptly.
    pub(crate) fn end_frame(&mut self, frame: u64) {
        self.frame = frame;
        self.source_groups.retain_recent(frame, 4);
    }

    fn follow_device(&mut self, context: &GpuContext) {
        if self.generation != context.generation() {
            self.shared = None;
            self.pipelines.clear();
            for (uniform, _) in self.params_slots.drain(..) {
                uniform.destroy();
            }
            self.params_cursor = 0;
            self.source_groups.clear();
            self.generation = context.generation();
        }
    }

    fn shared(&mut self, context: &GpuContext, image_layout: &wgpu::BindGroupLayout) -> &Shared {
        self.follow_device(context);
        self.shared.get_or_insert_with(|| {
            let device = &context.device;
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("blur"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("../../shaders/common_erf.wgsl"),
                        "\n",
                        include_str!("../../shaders/blur.wgsl"),
                    )
                    .into(),
                ),
            });
            let params_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("blur params"),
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
                label: Some("blur"),
                bind_group_layouts: &[Some(image_layout), Some(&params_layout)],
                immediate_size: 0,
            });
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            Shared {
                module,
                layout,
                params_layout,
                sampler,
            }
        })
    }

    /// Makes each pipeline that blurs are drawn with: for each kind of channels, downsampled or not.
    pub(crate) fn make_every_pipeline(
        &mut self,
        context: &GpuContext,
        image_layout: &wgpu::BindGroupLayout,
    ) {
        self.shared(context, image_layout);

        for channels in [Channels::Color, Channels::Alpha, Channels::InverseAlpha] {
            for downsample in [false, true] {
                self.pipeline(context, channels.format(), downsample);
            }
        }
    }

    fn pipeline(
        &mut self,
        context: &GpuContext,
        format: wgpu::TextureFormat,
        downsample: bool,
    ) -> wgpu::RenderPipeline {
        if let Some(found) = self.pipelines.get(&(format, downsample)) {
            return found.clone();
        }
        elg_core::elg_zone!("pipeline blur");

        let shared = self.shared.as_ref().expect("created by the caller");
        // The label names the pass and the format, so that an error of the device says which
        // pipeline it was.
        let label = format!(
            "blur {} to {format:?}",
            if downsample { "downsample" } else { "gaussian" }
        );
        let pipeline = context
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(&label),
                layout: Some(&shared.layout),
                vertex: wgpu::VertexState {
                    module: &shared.module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shared.module,
                    entry_point: Some(if downsample {
                        "fs_downsample"
                    } else {
                        "fs_main"
                    }),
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
                cache: context.pipeline_cache(),
            });
        context.note_pipeline_made();
        self.pipelines
            .insert((format, downsample), pipeline.clone());
        pipeline
    }

    /// Records one blur step into `encoder`: reads `source`, writes `target` within `scissor`.
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        context: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        image_layout: &wgpu::BindGroupLayout,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        downsample: bool,
        params: Params,
        scissor: (u32, u32),
    ) {
        let pipeline = self.pipeline(context, format, downsample);
        let shared = self.shared.as_ref().expect("created by the caller");
        let device = &context.device;
        let frame = self.frame;

        let source_group =
            self.source_groups
                .get_or_insert(source, frame, CACHED_BLUR_SOURCES, || {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("blur source"),
                        layout: image_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(source),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&shared.sampler),
                            },
                        ],
                    })
                });

        let slot = self.params_cursor;
        self.params_cursor += 1;
        if slot >= self.params_slots.len() {
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("blur params"),
                size: size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let params_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("blur params"),
                layout: &shared.params_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            });
            self.params_slots.push((uniform, params_group));
        }
        let (uniform, params_group) = &self.params_slots[slot];
        context
            .queue
            .write_buffer(uniform, 0, bytemuck::bytes_of(&params));

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blur"),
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
        pass.set_scissor_rect(0, 0, scissor.0, scissor.1);
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &source_group, &[]);
        pass.set_bind_group(1, params_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Records a Gaussian blur into `encoder`, acquiring transient textures from `pool` and
    /// storing them in `keep` so they return to `pool` after the frame's single submit.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blur_into(
        &mut self,
        context: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pool: &mut TexturePool,
        keep: &mut Vec<(wgpu::Texture, wgpu::TextureView)>,
        image_layout: &wgpu::BindGroupLayout,
        source: &wgpu::TextureView,
        size: (u32, u32),
        sigma: f32,
        channels: Channels,
        clamp_edges: bool,
    ) -> wgpu::TextureView {
        self.shared(context, image_layout);
        let format = channels.format();
        let factor = downsample_factor(sigma);
        let reduced = (
            size.0.div_ceil(factor).max(1),
            size.1.div_ceil(factor).max(1),
        );
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        // The first step reads the source in its own channels; the later ones read what it wrote.
        let first_mode = channels.mode();
        let later_mode = if channels != Channels::Color {
            1.0
        } else {
            2.0
        };
        let edges = if clamp_edges { 1.0 } else { 0.0 };
        let params =
            |region: (u32, u32), direction: [f32; 2], sigma: f32, mode: f32, factor: f32| Params {
                region: [region.0 as f32, region.1 as f32],
                direction,
                sigma,
                mode,
                clamp_edges: edges,
                factor,
            };
        let mut mode = first_mode;
        let (mut source_view, mut region) = (source.clone(), size);
        if factor > 1 {
            let (texture, view) =
                pool.acquire(context, "blur reduced", reduced.0, reduced.1, format, usage);
            self.step(
                context,
                encoder,
                image_layout,
                &source_view,
                &view,
                format,
                true,
                params(region, [0.0; 2], 0.0, mode, factor as f32),
                reduced,
            );
            source_view = view.clone();
            keep.push((texture, view));
            region = reduced;
            mode = later_mode;
        }
        let reduced_sigma = sigma / factor as f32;
        let (middle, middle_view) =
            pool.acquire(context, "blur middle", reduced.0, reduced.1, format, usage);
        self.step(
            context,
            encoder,
            image_layout,
            &source_view,
            &middle_view,
            format,
            false,
            params(region, [1.0, 0.0], reduced_sigma, mode, 1.0),
            reduced,
        );
        let middle_src = middle_view.clone();
        keep.push((middle, middle_view));
        let (texture, view) = if channels == Channels::InverseAlpha {
            pool.acquire_exact(context, "blur result", reduced.0, reduced.1, format, usage)
        } else {
            pool.acquire(context, "blur result", reduced.0, reduced.1, format, usage)
        };
        let result_scissor = (
            (reduced.0 + 1).min(texture.width()),
            (reduced.1 + 1).min(texture.height()),
        );
        self.step(
            context,
            encoder,
            image_layout,
            &middle_src,
            &view,
            format,
            false,
            params(region, [0.0, 1.0], reduced_sigma, later_mode, 1.0),
            result_scissor,
        );
        let result = view.clone();
        keep.push((texture, view));
        result
    }

    /// Blurs `source` (a texture of `size` texels) by a Gaussian of `sigma` texels, and returns
    /// the blurred image, at a lower resolution when the blur is wide. With `clamp_edges`, what lies
    /// beyond the image repeats its edge instead of being transparent.
    #[allow(clippy::too_many_arguments)]
    pub fn blur(
        &mut self,
        context: &GpuContext,
        image_layout: &wgpu::BindGroupLayout,
        source: &wgpu::TextureView,
        size: (u32, u32),
        sigma: f32,
        channels: Channels,
        clamp_edges: bool,
    ) -> Blurred {
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("blur"),
            });
        let mut pool = TexturePool::default();
        let mut keep = Vec::new();
        let factor = downsample_factor(sigma);
        let reduced = (
            size.0.div_ceil(factor).max(1),
            size.1.div_ceil(factor).max(1),
        );
        let _ = self.blur_into(
            context,
            &mut encoder,
            &mut pool,
            &mut keep,
            image_layout,
            source,
            size,
            sigma,
            channels,
            clamp_edges,
        );
        {
            elg_core::elg_zone!("gpu submit: blur");

            context.submit([encoder.finish()]);
        }
        self.end_submission();
        context.checkpoint(format_args!("a blur into {:?}", channels.format()));
        let (texture, view) = keep.pop().expect("blur result");
        for (unused, _) in keep {
            unused.destroy();
        }
        Blurred {
            texture,
            view,
            size: reduced,
            factor,
        }
    }
}

impl Drop for Blur {
    fn drop(&mut self) {
        for (uniform, _) in self.params_slots.drain(..) {
            uniform.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_blurs_run_downsampled_so_the_kernel_stays_bounded() {
        assert_eq!(
            [
                downsample_factor(0.0),
                downsample_factor(5.0),
                downsample_factor(12.0)
            ],
            [1, 1, 1]
        );
        assert_eq!(downsample_factor(12.1), 2);
        assert_eq!(downsample_factor(100.0), 9);
        for sigma in [2.0_f32, 50.0, 200.0, 2500.0, 1.0e6] {
            assert!(
                sigma / downsample_factor(sigma) as f32 <= MAX_SIGMA_TEXELS + 1e-3
                    || downsample_factor(sigma) == 1024
            );
        }
        assert_eq!(downsample_factor(f32::NAN), 1);
    }
}
