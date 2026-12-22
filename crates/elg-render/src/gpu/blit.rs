//! Copying an image into another of the same size, in any format that can be drawn into.

use crate::gpu::GpuContext;
use std::collections::HashMap;

struct Shared {
    module: wgpu::ShaderModule,
    group_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
}

/// The pipelines that copy an image into a target, made for each format of target that is asked
/// for.
#[derive(Default)]
pub struct Blit {
    shared: Option<Shared>,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    /// Cached bind group for the most recently blitted source texture view (steady-state frames
    /// blit the same offscreen target until the window resizes).
    cached_source: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    /// The device they were made for.
    generation: u64,
}

/// Destination parameters for [`Blit::draw_into`].
pub(crate) struct BlitTarget<'a> {
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub area: (u32, u32),
    pub margin: [f32; 4],
}

impl Blit {
    fn shared(&mut self, context: &GpuContext) -> &Shared {
        self.shared.get_or_insert_with(|| {
            let device = &context.device;

            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("blit"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/blit.wgsl").into()),
            });

            let group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("blit"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });

            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("blit"),
                bind_group_layouts: &[Some(&group_layout)],
                immediate_size: 0,
            });

            Shared {
                module,
                group_layout,
                layout,
            }
        })
    }

    /// Makes the pipeline that copies into `format`: its shaders are those of every format.
    pub(crate) fn make_pipeline(&mut self, context: &GpuContext, format: wgpu::TextureFormat) {
        self.pipeline(context, format);
    }

    fn pipeline(
        &mut self,
        context: &GpuContext,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        if let Some(found) = self.pipelines.get(&format) {
            return found.clone();
        }

        elg_core::elg_zone!("pipeline blit");

        let shared = self.shared(context);

        let pipeline = context
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("blit"),
                layout: Some(&shared.layout),
                vertex: wgpu::VertexState {
                    module: &shared.module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shared.module,
                    entry_point: Some("fs_main"),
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
        self.pipelines.insert(format, pipeline.clone());

        pipeline
    }

    /// Records a blit pass into `encoder`.
    pub(crate) fn draw_into(
        &mut self,
        context: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        target: BlitTarget<'_>,
    ) {
        // What was made for a device that has been replaced is of no use.
        if self.generation != context.generation() {
            self.shared = None;
            self.pipelines.clear();
            self.cached_source = None;
            self.generation = context.generation();
        }

        let pipeline = self.pipeline(context, target.format);
        let shared = self.shared.as_ref().expect("made by pipeline");

        let group = if let Some((cached_view, cached_group)) = &self.cached_source
            && cached_view == source
        {
            cached_group.clone()
        } else {
            let group = context
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("blit"),
                    layout: &shared.group_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    }],
                });
            self.cached_source = Some((source.clone(), group.clone()));
            group
        };

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: f64::from(target.margin[0]),
                        g: f64::from(target.margin[1]),
                        b: f64::from(target.margin[2]),
                        a: f64::from(target.margin[3]),
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_viewport(
            0.0,
            0.0,
            target.area.0 as f32,
            target.area.1 as f32,
            0.0,
            1.0,
        );
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draws all of `source`, which is `area` pixels wide and high, into the top left corner of `target`, a view of
    /// `format` at least that size, one pixel to a pixel, and fills the rest of `target` with `margin` (linear,
    /// premultiplied).
    pub fn draw(
        &mut self,
        context: &GpuContext,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        area: (u32, u32),
        margin: [f32; 4],
    ) {
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("blit"),
            });

        self.draw_into(
            context,
            &mut encoder,
            source,
            BlitTarget {
                view: target,
                format,
                area,
                margin,
            },
        );

        {
            elg_core::elg_zone!("gpu submit: blit");

            context.queue.submit([encoder.finish()]);
        }
        context.checkpoint(format_args!("a blit"));
    }
}
