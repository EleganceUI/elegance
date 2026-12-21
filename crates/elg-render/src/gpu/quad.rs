//! The quad pipeline: one instanced, shader-drawn primitive for rectangles, shadows, glyphs,
//! images and layers, in painter's order.

use crate::gpu::{GpuContext, TARGET_FORMAT};
use bytemuck::{Pod, Zeroable};
use std::sync::OnceLock;

/// What the shader draws for an instance (`params.y`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    /// A rounded rectangle with fill and border.
    Rect = 0,
    Glyph = 1,
    /// A layer's image.
    Layer = 2,
    /// A layer's blurred alpha, tinted: its drop shadow.
    LayerShadow = 3,
    BoxShadow = 4,
    /// A filled path, through its coverage mask.
    Path = 5,
    Image = 6,
    InnerShadow = 7,
    /// A layer's inner shadow: its blurred inverse alpha where the layer's content is.
    LayerInnerShadow = 8,
}

/// How a rectangle is filled (`params.z`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Paint {
    Solid = 0,
    Linear = 1,
    Radial = 2,
    Elliptical = 3,
    Angular = 4,
    Backdrop = 5,
}

/// One primitive, 160 bytes, laid out as the shader's instance inputs: ten vectors of four floats.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Pod, Zeroable)]
pub struct QuadInstance {
    /// x, y, width, height in pixels.
    pub rect: [f32; 4],
    /// Corner radii (top-left, top-right, bottom-right, bottom-left), or texture coordinates.
    pub shape: [f32; 4],
    /// Linear premultiplied colour.
    pub color: [f32; 4],
    /// Linear premultiplied border colour, or per-kind values.
    pub border_color: [f32; 4],
    /// x: border width or similar; y: kind; z: paint; w: first gradient stop.
    pub params: [f32; 4],
    /// The paint's geometry.
    pub gradient: [f32; 4],
    /// The innermost clip's rectangle.
    pub clip_rect: [f32; 4],
    /// The innermost clip's corner radii.
    pub clip_radii: [f32; 4],
    /// x: stop count; y: shadow sigma; zw: per-kind.
    pub extra: [f32; 4],
    /// The rectangle of the enclosing clips.
    pub clip_scissor: [f32; 4],
}

impl QuadInstance {
    /// An instance of `kind` with everything else zero.
    pub fn new(kind: Kind) -> Self {
        Self {
            params: [0.0, kind as u32 as f32, 0.0, 0.0],
            ..Self::default()
        }
    }

    /// Selects the paint and where its stops start.
    pub fn with_paint(mut self, paint: Paint, first_stop: u32, stop_count: u32) -> Self {
        self.params[2] = paint as u32 as f32;
        self.params[3] = first_stop as f32;
        self.extra[0] = stop_count as f32;
        self
    }
}

const _: () = assert!(std::mem::size_of::<QuadInstance>() == 160);

/// What one pass draws: the instances, the gradient stop table they index, and which image each
/// stretch of them samples.
#[derive(Clone, Copy)]
pub struct Draw<'a> {
    /// The instances, in painter's order.
    pub instances: &'a [QuadInstance],
    /// The gradient stops.
    pub stops: &'a [[f32; 4]],
    /// Stretches of instances that share an image.
    pub runs: &'a [Run],
    /// The second image (group 2): a snapshot of what the pass drew before, for the instances
    /// that read it. A blank texel when there is none.
    pub second: Option<&'a wgpu::BindGroup>,
    /// Draw by keeping only the destination's share the source's alpha leaves, to mask it.
    pub masking: bool,
    /// Limits drawing to this rectangle of the target, in pixels: x, y, width, height.
    pub scissor: Option<[u32; 4]>,
}

/// A stretch of instances drawn with the same image bound, or none.
pub struct Run {
    /// Which instances.
    pub instances: std::ops::Range<u32>,
    /// The image's texture and sampler.
    pub image: Option<wgpu::BindGroup>,
    /// A second image for just this run, instead of the pass's.
    pub second: Option<wgpu::BindGroup>,
}

/// How many entries of the stop table are in a row of its texture (`STOPS_WIDTH` of the shader).
const STOPS_WIDTH: u32 = 1024;

/// The stop table as a texture of `STOPS_WIDTH` entries to a row, the rows after the last entry
/// zero. A texture and not a storage buffer, so that the adapters that have none (WebGL) draw too.
fn stops_texture(context: &GpuContext, stops: &[[f32; 4]]) -> wgpu::TextureView {
    let rows = (stops.len() as u32).div_ceil(STOPS_WIDTH).max(1);
    let mut data = stops.to_vec();

    data.resize((rows * STOPS_WIDTH) as usize, [0.0; 4]);

    let size = wgpu::Extent3d {
        width: STOPS_WIDTH,
        height: rows,
        depth_or_array_layers: 1,
    };
    let texture = context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("stops"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });

    context.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&data),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(STOPS_WIDTH * 16),
            rows_per_image: Some(rows),
        },
        size,
    );

    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// The pipeline, created when the first frame needs it.
pub struct QuadPipeline {
    /// For draws of rectangles, text, paths and images (`fs_basic`): what a first frame needs, with much
    /// less shader to compile than `full`.
    basic: Variants,
    /// For every other draw (`fs_main`), made when one first needs it.
    full: OnceLock<Variants>,
    maker: Maker,
    /// Layout of group 0 and group 2: a texture and a sampler.
    pub image_layout: wgpu::BindGroupLayout,
    /// Layout of group 1: gradient stops and the frame uniform.
    pub frame_layout: wgpu::BindGroupLayout,
    image: wgpu::BindGroup,
    /// The trilinear sampler images are drawn with.
    pub sampler: wgpu::Sampler,
}

/// The pipelines of one fragment shader: drawing over the destination, and masking it.
pub struct Variants {
    pipeline: wgpu::RenderPipeline,
    masking: wgpu::RenderPipeline,
}

impl Variants {
    fn get(&self, masking: bool) -> &wgpu::RenderPipeline {
        if masking {
            &self.masking
        } else {
            &self.pipeline
        }
    }
}

/// What is needed to make the pipelines of another fragment shader of the quad module.
struct Maker {
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    attributes: Vec<wgpu::VertexAttribute>,
}

impl Maker {
    /// The pipelines of the fragment shader `entry_point`.
    fn variants(&self, context: &GpuContext, entry_point: &str) -> Variants {
        context.note_pipeline_made();

        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        // Masking keeps the destination's share that the source's alpha leaves.
        let keep = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::SrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };

        Variants {
            pipeline: self.make(
                context,
                entry_point,
                "quad",
                wgpu::BlendState {
                    color: over,
                    alpha: over,
                },
            ),
            masking: self.make(
                context,
                entry_point,
                "quad masking",
                wgpu::BlendState {
                    color: keep,
                    alpha: keep,
                },
            ),
        }
    }

    fn make(
        &self,
        context: &GpuContext,
        entry_point: &str,
        label: &'static str,
        blend: wgpu::BlendState,
    ) -> wgpu::RenderPipeline {
        context
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<QuadInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &self.attributes,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.module,
                    entry_point: Some(entry_point),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: context.pipeline_cache(),
            })
    }
}

/// Whether drawing `instances` needs the whole fragment shader: some instance is of a kind that the basic one
/// leaves out, or fills with a material's backdrop. An instance that is not known is drawn by the whole one.
fn needs_full(instances: &[QuadInstance]) -> bool {
    instances.iter().any(|instance| {
        let kind = instance.params[1];
        let paint = instance.params[2];

        let basic_kind = [Kind::Rect, Kind::Glyph, Kind::Path, Kind::Image]
            .into_iter()
            .any(|basic| kind == basic as u32 as f32);

        !basic_kind || paint == Paint::Backdrop as u32 as f32
    })
}

fn image_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("quad image"),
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
    })
}

impl QuadPipeline {
    pub(crate) fn new(context: &GpuContext) -> Self {
        elg_core::elg_zone!("pipeline quad");

        let device = &context.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("quad"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/quad.wgsl").into()),
        });
        let image_layout = image_layout(device);
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("quad frame"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("quad"),
            bind_group_layouts: &[
                Some(&image_layout),
                Some(&frame_layout),
                Some(&image_layout),
            ],
            immediate_size: 0,
        });
        let attributes: Vec<wgpu::VertexAttribute> = (0..10)
            .map(|i| wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: i * 16,
                shader_location: i as u32,
            })
            .collect();
        let maker = Maker {
            module,
            layout,
            attributes,
        };
        let basic = maker.variants(context, "fs_basic");
        // Groups 0 and 2 hold a transparent texel until a primitive needs a real image.
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("quad blank"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let image = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("quad blank"),
            layout: &image_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            basic,
            full: OnceLock::new(),
            maker,
            image_layout,
            frame_layout,
            sampler,
            image,
        }
    }

    /// The pipelines of the whole fragment shader, made when this is first asked.
    pub fn full(&self, context: &GpuContext) -> &Variants {
        self.full.get_or_init(|| {
            elg_core::elg_zone!("pipeline quad (whole shader)");

            self.maker.variants(context, "fs_main")
        })
    }

    /// Whether the pipelines of the whole fragment shader have been made.
    pub fn is_full_created(&self) -> bool {
        self.full.get().is_some()
    }

    /// Draws `instances` in order into `target`, after clearing it to `clear` (linear, premultiplied)
    /// when given, or keeping what is there. `stops` is the gradient stop table the instances index.
    pub fn draw(
        &self,
        context: &GpuContext,
        target: &wgpu::TextureView,
        size: (u32, u32),
        clear: Option<[f32; 4]>,
        draw: &Draw<'_>,
    ) {
        let Draw {
            instances,
            stops,
            runs,
            second,
            masking,
            scissor,
        } = *draw;
        let device = &context.device;
        let stop_data: &[[f32; 4]] = if stops.is_empty() {
            &[[0.0; 4]; 2]
        } else {
            stops
        };
        let stops_view = stops_texture(context, stop_data);
        let frame = [size.0 as f32, size.1 as f32, 0.0, 0.0];
        let frame_buffer = super::buffer_with_contents(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("frame"),
                contents: bytemuck::bytes_of(&frame),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("quad frame"),
            layout: &self.frame_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&stops_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: frame_buffer.as_entire_binding(),
                },
            ],
        });
        let instance_buffer = (!instances.is_empty()).then(|| {
            super::buffer_with_contents(
                device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("quads"),
                    contents: bytemuck::cast_slice(instances),
                    usage: wgpu::BufferUsages::VERTEX,
                },
            )
        });
        let load = match clear {
            Some([r, g, b, a]) => wgpu::LoadOp::Clear(wgpu::Color {
                r: r.into(),
                g: g.into(),
                b: b.into(),
                a: a.into(),
            }),
            None => wgpu::LoadOp::Load,
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("quads"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("quads"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some([x, y, w, h]) = scissor {
                pass.set_scissor_rect(x, y, w, h);
            }
            if let Some(buffer) = &instance_buffer {
                let variants = if needs_full(instances) {
                    self.full(context)
                } else {
                    &self.basic
                };

                pass.set_pipeline(variants.get(masking));
                pass.set_bind_group(1, &frame_group, &[]);
                pass.set_bind_group(2, second.unwrap_or(&self.image), &[]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                for run in runs {
                    pass.set_bind_group(0, run.image.as_ref().unwrap_or(&self.image), &[]);
                    pass.set_bind_group(
                        2,
                        run.second.as_ref().or(second).unwrap_or(&self.image),
                        &[],
                    );
                    pass.draw(0..4, run.instances.clone());
                }
            }
        }
        {
            elg_core::elg_zone!("gpu submit: quads");

            context.queue.submit([encoder.finish()]);
        }
        context.checkpoint(format_args!("a quad pass"));
    }
}

/// Holds the quad pipeline, creating it on first use (no pipeline exists until a frame needs one).
#[derive(Default)]
pub struct LazyQuadPipeline(OnceLock<QuadPipeline>);

impl LazyQuadPipeline {
    /// The pipeline, creating it if this is the first call.
    pub fn get(&self, context: &GpuContext) -> &QuadPipeline {
        self.0.get_or_init(|| QuadPipeline::new(context))
    }

    /// Whether the pipeline has been created yet.
    pub fn is_created(&self) -> bool {
        self.0.get().is_some()
    }

    /// Whether the pipelines of the whole fragment shader have been made (a frame of rectangles, text, paths
    /// and images does not need them).
    pub fn is_full_created(&self) -> bool {
        self.0.get().is_some_and(QuadPipeline::is_full_created)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 9] = [
        Kind::Rect,
        Kind::Glyph,
        Kind::Layer,
        Kind::LayerShadow,
        Kind::BoxShadow,
        Kind::Path,
        Kind::Image,
        Kind::InnerShadow,
        Kind::LayerInnerShadow,
    ];
    const PAINTS: [Paint; 6] = [
        Paint::Solid,
        Paint::Linear,
        Paint::Radial,
        Paint::Elliptical,
        Paint::Angular,
        Paint::Backdrop,
    ];

    #[test]
    fn only_rectangles_glyphs_paths_and_images_without_a_backdrop_are_drawn_by_the_basic_shader() {
        for kind in KINDS {
            for paint in PAINTS {
                let instance = QuadInstance::new(kind).with_paint(paint, 0, 0);
                let basic = matches!(kind, Kind::Rect | Kind::Glyph | Kind::Path | Kind::Image)
                    && paint != Paint::Backdrop;

                assert_eq!(
                    needs_full(&[instance]),
                    !basic,
                    "{kind:?} filled with {paint:?}"
                );
            }
        }
    }

    #[test]
    fn one_instance_that_needs_the_whole_shader_makes_the_draw_use_it() {
        let rect = QuadInstance::new(Kind::Rect);
        let shadow = QuadInstance::new(Kind::BoxShadow);

        assert!(!needs_full(&[]));
        assert!(!needs_full(&[rect, rect]));
        assert!(needs_full(&[rect, shadow, rect]));
    }

    #[test]
    fn a_kind_the_shader_does_not_know_is_drawn_by_the_whole_one() {
        let mut unknown = QuadInstance::new(Kind::Rect);

        unknown.params[1] = 42.0;

        assert!(needs_full(&[unknown]));
    }
}
