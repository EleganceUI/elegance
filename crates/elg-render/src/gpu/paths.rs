//! Filled paths: coverage masks made by stencil-then-cover, then drawn through the quad pipeline.

use crate::gpu::retention::{Idle, Retained, age_out_map, idle_of_map, release_from_map};
use crate::gpu::{GpuContext, Limits, Stamp, evict};
use bytemuck::{Pod, Zeroable};
use elg_geometry::{FillRule, Point, Polyline};
use std::collections::HashMap;
use std::sync::Arc;

/// The coverage mask format: one 8-bit channel.
pub const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
const STENCIL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Stencil8;
/// Samples per pixel for anti-aliased masks, the count every backend supports.
pub const MASK_SAMPLES: u32 = 4;

/// Linear supersampling factor applied on top of 4x MSAA for path masks (2x2 x 4x = 16x effective
/// coverage per screen pixel, resolved in a single hardware bilinear fetch when compositing).
const MASK_SUPERSAMPLE: u32 = 2;

/// Everything that decides what a path's mask looks like.
#[derive(Debug, Clone)]
pub struct PathMask {
    /// The flattened outline, in the path's own coordinates.
    pub polygons: Arc<Vec<Polyline>>,
    /// Scale from path coordinates to window pixels.
    pub scale: f32,
    /// Where the path's origin lands, in window pixels.
    pub offset: Point,
    /// The window pixel at the mask's top-left corner.
    pub origin: (i32, i32),
    /// The mask's size in pixels.
    pub size: (u32, u32),
    /// How overlaps are filled.
    pub rule: FillRule,
}

/// Two masks are the same picture when these match.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MaskKey {
    polygons: usize,
    scale: u32,
    local_offset: (u32, u32),
    size: (u32, u32),
    even_odd: bool,
    samples: u32,
}

fn canonical_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0_f32.to_bits()
    } else {
        value.to_bits()
    }
}

impl PathMask {
    /// The cache key of this mask when drawn with `samples` samples per pixel.
    pub fn key(&self, samples: u32) -> MaskKey {
        let local_x = self.offset.x - self.origin.0 as f32;
        let local_y = self.offset.y - self.origin.1 as f32;

        MaskKey {
            polygons: Arc::as_ptr(&self.polygons) as usize,
            scale: canonical_bits(self.scale),
            local_offset: (canonical_bits(local_x), canonical_bits(local_y)),
            size: self.size,
            even_odd: self.rule == FillRule::EvenOdd,
            samples,
        }
    }

    /// The fan triangles of every polygon, in mask texels (scaled by `supersample`).
    fn triangles(&self, supersample: u32) -> Vec<[f32; 2]> {
        let s = supersample as f32;
        let to_mask = |p: Point| {
            [
                (p.x * self.scale + self.offset.x - self.origin.0 as f32) * s,
                (p.y * self.scale + self.offset.y - self.origin.1 as f32) * s,
            ]
        };
        let mut out = Vec::new();
        for polygon in self.polygons.iter() {
            let points = &polygon.points;
            for i in 1..points.len().saturating_sub(1) {
                out.extend([
                    to_mask(points[0]),
                    to_mask(points[i]),
                    to_mask(points[i + 1]),
                ]);
            }
        }
        out
    }
}

struct Mask {
    stamp: Stamp,
    /// Keeps the polygons alive so the key's address is not reused by another path.
    _polygons: Arc<Vec<Polyline>>,
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Step {
    Stencil { even_odd: bool, samples: u32 },
    Cover { samples: u32 },
}

/// The pipelines that make masks, created as paths need them, and the masks already made.
#[derive(Default)]
pub struct PathMasks {
    shared: Option<Shared>,
    pipelines: HashMap<Step, wgpu::RenderPipeline>,
    masks: HashMap<MaskKey, Mask>,
    frame: u64,
    now: f64,
}

struct Shared {
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    frame_layout: wgpu::BindGroupLayout,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Viewport([f32; 4]);

impl PathMasks {
    fn shared(&mut self, context: &GpuContext) -> &Shared {
        self.shared.get_or_insert_with(|| {
            let device = &context.device;
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("path"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/path.wgsl").into()),
            });
            let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("path frame"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("path"),
                bind_group_layouts: &[Some(&frame_layout)],
                immediate_size: 0,
            });
            Shared {
                module,
                layout,
                frame_layout,
            }
        })
    }

    /// Makes each pipeline that masks are drawn with, as paths of every kind would.
    pub(crate) fn make_every_pipeline(&mut self, context: &GpuContext) {
        for even_odd in [false, true] {
            self.pipeline(
                context,
                Step::Stencil {
                    even_odd,
                    samples: MASK_SAMPLES,
                },
            );
        }

        self.pipeline(
            context,
            Step::Cover {
                samples: MASK_SAMPLES,
            },
        );
    }

    fn pipeline(&mut self, context: &GpuContext, step: Step) -> &wgpu::RenderPipeline {
        if !self.pipelines.contains_key(&step) {
            let shared = self.shared(context);
            let (module, layout) = (shared.module.clone(), shared.layout.clone());
            let (vertex_entry, stencil, samples, buffers, targets) = match step {
                Step::Stencil { even_odd, samples } => {
                    let (front, back) = if even_odd {
                        let flip = wgpu::StencilFaceState {
                            compare: wgpu::CompareFunction::Always,
                            fail_op: wgpu::StencilOperation::Keep,
                            depth_fail_op: wgpu::StencilOperation::Keep,
                            pass_op: wgpu::StencilOperation::Invert,
                        };
                        (flip, flip)
                    } else {
                        let face = |op| wgpu::StencilFaceState {
                            compare: wgpu::CompareFunction::Always,
                            fail_op: wgpu::StencilOperation::Keep,
                            depth_fail_op: wgpu::StencilOperation::Keep,
                            pass_op: op,
                        };
                        (
                            face(wgpu::StencilOperation::IncrementWrap),
                            face(wgpu::StencilOperation::DecrementWrap),
                        )
                    };
                    (
                        "vs_fill",
                        wgpu::StencilState {
                            front,
                            back,
                            read_mask: 0xFF,
                            write_mask: 0xFF,
                        },
                        samples,
                        true,
                        wgpu::ColorWrites::empty(),
                    )
                }
                Step::Cover { samples } => {
                    let inside = wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::NotEqual,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Keep,
                    };
                    (
                        "vs_cover",
                        wgpu::StencilState {
                            front: inside,
                            back: inside,
                            read_mask: 0xFF,
                            write_mask: 0,
                        },
                        samples,
                        false,
                        wgpu::ColorWrites::RED,
                    )
                }
            };
            let vertex_buffers = [Some(wgpu::VertexBufferLayout {
                array_stride: 8,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 0,
                    shader_location: 0,
                }],
            })];
            elg_core::elg_zone!("pipeline path");

            let pipeline = context
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("path"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some(vertex_entry),
                        compilation_options: Default::default(),
                        buffers: if buffers { &vertex_buffers } else { &[] },
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_coverage"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: MASK_FORMAT,
                            blend: None,
                            write_mask: targets,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: STENCIL_FORMAT,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::Always),
                        stencil,
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        mask: !0,
                        alpha_to_coverage_enabled: false,
                    },
                    multiview_mask: None,
                    cache: context.pipeline_cache(),
                });
            context.note_pipeline_made();
            self.pipelines.insert(step, pipeline);
        }
        &self.pipelines[&step]
    }

    /// The bind group (mask texture and sampler) for `mask`, recording its rasterization into
    /// `encoder` if it is new.
    pub(crate) fn bind_group_into(
        &mut self,
        context: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        mask: &PathMask,
        samples: u32,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Option<wgpu::BindGroup> {
        let key = mask.key(samples);
        if let Some(found) = self.masks.get_mut(&key) {
            found.stamp.touch(self.frame, self.now);
            return Some(found.bind_group.clone());
        }
        let (width, height) = mask.size;
        let limit = context.device.limits().max_texture_dimension_2d;
        // Supersample 2x2 on top of 4x MSAA (16x effective coverage) when the mask fits within
        // the device texture limit, falling back cleanly to 1x for huge paths or `Effects::Fewer`.
        let supersample = if samples > 1
            && width.saturating_mul(MASK_SUPERSAMPLE) <= limit
            && height.saturating_mul(MASK_SUPERSAMPLE) <= limit
        {
            MASK_SUPERSAMPLE
        } else {
            1
        };
        let (tex_w, tex_h) = (width * supersample, height * supersample);
        let triangles = mask.triangles(supersample);
        if width == 0 || height == 0 || width > limit || height > limit || triangles.is_empty() {
            return None;
        }
        let device = &context.device;
        let size = wgpu::Extent3d {
            width: tex_w,
            height: tex_h,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("path mask"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MASK_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        let scratch = |format, label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let samples_texture = (samples > 1).then(|| scratch(MASK_FORMAT, "path samples"));
        let stencil_texture = scratch(STENCIL_FORMAT, "path stencil");
        let samples_view = samples_texture
            .as_ref()
            .map(|t| t.create_view(&Default::default()));
        let stencil_view = stencil_texture.create_view(&Default::default());

        let viewport = Viewport([tex_w as f32, tex_h as f32, 0.0, 0.0]);
        let uniform = super::buffer_with_contents(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("path viewport"),
                contents: bytemuck::bytes_of(&viewport),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let vertices = super::buffer_with_contents(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("path fan"),
                contents: bytemuck::cast_slice(&triangles),
                usage: wgpu::BufferUsages::VERTEX,
            },
        );
        let even_odd = mask.rule == FillRule::EvenOdd;
        self.pipeline(context, Step::Stencil { even_odd, samples });
        self.pipeline(context, Step::Cover { samples });
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path frame"),
            layout: &self.shared.as_ref().expect("created above").frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        {
            let (color_view, resolve) = match &samples_view {
                Some(multisampled) => (multisampled, Some(&view)),
                None => (&view, None),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("path mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: if resolve.is_some() {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &stencil_view,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &frame_group, &[]);
            pass.set_pipeline(&self.pipelines[&Step::Stencil { even_odd, samples }]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..triangles.len() as u32, 0..1);
            pass.set_pipeline(&self.pipelines[&Step::Cover { samples }]);
            pass.set_stencil_reference(0);
            pass.draw(0..3, 0..1);
        }
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("path mask"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        let stamp = Stamp::new(self.frame, self.now, u64::from(tex_w) * u64::from(tex_h));
        self.masks.insert(
            key,
            Mask {
                stamp,
                _polygons: mask.polygons.clone(),
                _texture: texture,
                bind_group: bind_group.clone(),
            },
        );
        Some(bind_group)
    }

    /// The bind group (mask texture and sampler) for `mask`, drawing the mask first if it is new.
    pub fn bind_group(
        &mut self,
        context: &GpuContext,
        mask: &PathMask,
        samples: u32,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Option<wgpu::BindGroup> {
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("path mask"),
            });
        let group = self.bind_group_into(context, &mut encoder, mask, samples, layout, sampler);
        {
            elg_core::elg_zone!("gpu submit: path mask");

            context.queue.submit([encoder.finish()]);
        }
        context.checkpoint(format_args!("a path mask"));
        group
    }

    /// Starts frame number `frame` at time `now`: masks the frame uses are stamped with them.
    pub fn begin_frame(&mut self, frame: u64, now: f64) {
        self.frame = frame;
        self.now = now;
    }

    /// Releases masks no frame has used for 5 seconds, and the least recently used ones beyond 64 MB,
    /// leaving those this frame drew with.
    pub fn end_frame(&mut self) -> usize {
        let limits = Limits {
            max_age: 5.0,
            budget: 64 << 20,
        };
        evict(
            &mut self.masks,
            |mask| mask.stamp,
            self.frame,
            self.now,
            limits,
        )
    }

    /// How many masks are cached.
    pub fn len(&self) -> usize {
        self.masks.len()
    }

    /// Whether no mask is cached.
    pub fn is_empty(&self) -> bool {
        self.masks.is_empty()
    }
}

impl Retained for PathMasks {
    fn age_out(&mut self) -> usize {
        age_out_map(
            &mut self.masks,
            |mask| mask.stamp,
            self.frame,
            self.now,
            5.0,
        )
    }

    fn idle(&self) -> Vec<Idle> {
        idle_of_map(&self.masks, |mask| mask.stamp, self.frame)
    }

    fn release(&mut self, ids: &std::collections::HashSet<u64>) {
        release_from_map(&mut self.masks, ids);
    }
}
