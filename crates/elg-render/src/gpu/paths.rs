//! Filled paths: coverage masks made by stencil-then-cover, then drawn through the quad pipeline.

use crate::gpu::retention::{Idle, Retained, idle_of_map};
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

/// Minimum reusable vertex buffer capacity for path fan triangles (16 KiB).
const MIN_PATH_VERTEX_BYTES: u64 = 16 * 1024;

/// Maximum bytes of idle transient MSAA scratch attachments kept between frames.
const MSAA_SCRATCH_BUDGET: u64 = 32 << 20;

/// Maximum bytes of recycled `R8Unorm` mask textures kept ready for reuse.
const FREE_MASK_BUDGET: u64 = 16 << 20;

/// Frames an unused MSAA scratch or recycled mask texture stays pooled before release.
const SCRATCH_IDLE_FRAMES: u64 = 60;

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
///
/// Keyed by polygon geometry content hash rather than `Arc::as_ptr` so immediate-mode `Canvas`
/// repaints reuse cached masks across frames instead of re-rasterizing identical static shapes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MaskKey {
    polygons_hash: (u64, u64),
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

/// Computes two independent 64-bit content hashes over a path's flattened polygons.
fn hash_polygons(polygons: &[Polyline]) -> (u64, u64) {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    let mix = |h1: &mut u64, h2: &mut u64, v: u64| {
        *h1 = (*h1 ^ v).wrapping_mul(0x0000_0100_0000_01b3);
        *h2 = (*h2 ^ v.rotate_left(17)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    };

    mix(&mut h1, &mut h2, polygons.len() as u64);
    for poly in polygons {
        mix(
            &mut h1,
            &mut h2,
            ((poly.points.len() as u64) << 1) | u64::from(poly.closed),
        );
        for p in &poly.points {
            let bits = (u64::from(canonical_bits(p.x)) << 32) | u64::from(canonical_bits(p.y));
            mix(&mut h1, &mut h2, bits);
        }
    }
    (h1, h2)
}

/// Rounds a mask texture dimension up to a power-of-two bucket so rotating/resizing dynamic paths
/// reuse the same MSAA scratch and recycled mask textures without per-frame GPU allocations.
fn bucket_side(n: u32, limit: u32) -> u32 {
    n.max(32)
        .checked_next_power_of_two()
        .unwrap_or(limit)
        .min(limit)
        .max(n)
}

impl PathMask {
    /// The cache key of this mask when drawn with `samples` samples per pixel.
    pub fn key(&self, samples: u32) -> MaskKey {
        let local_x = self.offset.x - self.origin.0 as f32;
        let local_y = self.offset.y - self.origin.1 as f32;

        MaskKey {
            polygons_hash: hash_polygons(&self.polygons),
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
    /// Exact geometry stored for collision-free content verification on cache lookup.
    polygons: Arc<Vec<Polyline>>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    alloc: (u32, u32),
    uv_max: [f32; 2],
}

/// Reusable transient MSAA color + stencil scratch attachments for one bucketed size and sample
/// count. Because every path mask pass clears on load and discards on store, one pair serves all
/// paths of that bucket across the frame without per-path texture creation.
struct MsaaScratch {
    _samples_texture: Option<wgpu::Texture>,
    samples_view: Option<wgpu::TextureView>,
    _stencil_texture: wgpu::Texture,
    stencil_view: wgpu::TextureView,
    last_frame: u64,
    bytes: u64,
}

/// An evicted `R8Unorm` mask texture + bind group kept ready for immediate reuse by future masks
/// of the same bucketed size.
struct FreeMask {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    last_frame: u64,
    bytes: u64,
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
    /// Reusable transient MSAA scratch attachments keyed by `(alloc_w, alloc_h, samples)`.
    msaa_scratch: HashMap<(u32, u32, u32), MsaaScratch>,
    msaa_scratch_bytes: u64,
    /// Cached viewport uniform bind groups keyed by `(alloc_w, alloc_h)`.
    viewports: HashMap<(u32, u32), wgpu::BindGroup>,
    /// Growing per-submission vertex buffer for path fan triangles, reset in `end_submission`.
    vertex_buf: Option<(wgpu::Buffer, u64)>,
    vertex_cursor: u64,
    /// Recycled `R8Unorm` mask textures + bind groups keyed by `(alloc_w, alloc_h)`.
    free_masks: HashMap<(u32, u32), Vec<FreeMask>>,
    free_mask_bytes: u64,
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

    /// Resets the per-submission vertex buffer write cursor after the encoder has been submitted.
    pub(crate) fn end_submission(&mut self) {
        self.vertex_cursor = 0;
    }

    /// Uploads `triangles` into a disjoint slice of the reusable vertex buffer for the current
    /// submission, growing the buffer when needed.
    fn stage_vertices(
        &mut self,
        context: &GpuContext,
        triangles: &[[f32; 2]],
    ) -> (wgpu::Buffer, u64, u64) {
        let bytes = bytemuck::cast_slice(triangles);
        let len = bytes.len() as u64;
        let aligned = len.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);

        let needs_grow = match &self.vertex_buf {
            Some((_, capacity)) => self.vertex_cursor.saturating_add(aligned) > *capacity,
            None => true,
        };

        if needs_grow {
            let current_cap = self.vertex_buf.as_ref().map_or(0, |(_, cap)| *cap);
            let needed = self.vertex_cursor.saturating_add(aligned);
            let new_cap = needed
                .max(current_cap.saturating_mul(2))
                .max(MIN_PATH_VERTEX_BYTES)
                .next_power_of_two();
            let buffer = context.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("path fan"),
                size: new_cap,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vertex_buf = Some((buffer, new_cap));
            self.vertex_cursor = 0;
        }

        let offset = self.vertex_cursor;
        self.vertex_cursor = offset.saturating_add(aligned);
        let buffer = self.vertex_buf.as_ref().expect("created above").0.clone();
        context.queue.write_buffer(&buffer, offset, bytes);

        (buffer, offset, len)
    }

    /// Returns a cached viewport uniform bind group for `(alloc_w, alloc_h)`.
    fn viewport_group(&mut self, context: &GpuContext, alloc: (u32, u32)) -> wgpu::BindGroup {
        if let Some(group) = self.viewports.get(&alloc) {
            return group.clone();
        }
        let frame_layout = self.shared(context).frame_layout.clone();
        let viewport = Viewport([alloc.0 as f32, alloc.1 as f32, 0.0, 0.0]);
        let uniform = super::buffer_with_contents(
            &context.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("path viewport"),
                contents: bytemuck::bytes_of(&viewport),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let group = context
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("path frame"),
                layout: &frame_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            });
        self.viewports.insert(alloc, group.clone());
        group
    }

    /// Returns pooled MSAA scratch views for `(alloc_w, alloc_h, samples)`.
    fn msaa_views(
        &mut self,
        context: &GpuContext,
        alloc: (u32, u32),
        samples: u32,
    ) -> (Option<wgpu::TextureView>, wgpu::TextureView) {
        let key = (alloc.0, alloc.1, samples);
        let frame = self.frame;
        if let Some(entry) = self.msaa_scratch.get_mut(&key) {
            entry.last_frame = frame;
            return (entry.samples_view.clone(), entry.stencil_view.clone());
        }

        let device = &context.device;
        let size = wgpu::Extent3d {
            width: alloc.0,
            height: alloc.1,
            depth_or_array_layers: 1,
        };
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
        let texels = u64::from(alloc.0) * u64::from(alloc.1) * u64::from(samples);
        let bytes = texels * if samples > 1 { 2 } else { 1 };
        self.msaa_scratch_bytes = self.msaa_scratch_bytes.saturating_add(bytes);
        self.msaa_scratch.insert(
            key,
            MsaaScratch {
                _samples_texture: samples_texture,
                samples_view: samples_view.clone(),
                _stencil_texture: stencil_texture,
                stencil_view: stencil_view.clone(),
                last_frame: frame,
                bytes,
            },
        );
        (samples_view, stencil_view)
    }

    /// Acquires a recycled `R8Unorm` mask texture + bind group for `alloc` or allocates a new one.
    fn acquire_mask_target(
        &mut self,
        context: &GpuContext,
        alloc: (u32, u32),
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> (wgpu::Texture, wgpu::TextureView, wgpu::BindGroup) {
        if let Some(entries) = self.free_masks.get_mut(&alloc)
            && let Some(free) = entries.pop()
        {
            self.free_mask_bytes = self.free_mask_bytes.saturating_sub(free.bytes);
            if entries.is_empty() {
                self.free_masks.remove(&alloc);
            }
            return (free.texture, free.view, free.bind_group);
        }

        let device = &context.device;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("path mask"),
            size: wgpu::Extent3d {
                width: alloc.0,
                height: alloc.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MASK_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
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
        (texture, view, bind_group)
    }

    /// Moves an evicted mask's `R8Unorm` texture into the free list when it is old enough that no
    /// in-flight GPU submission can still be sampling from it.
    fn recycle_mask(&mut self, evicted: Mask) {
        let bytes = u64::from(evicted.alloc.0) * u64::from(evicted.alloc.1);
        if self.frame.saturating_sub(evicted.stamp.frame) < 2
            || self.free_mask_bytes.saturating_add(bytes) > FREE_MASK_BUDGET
        {
            return;
        }
        self.free_mask_bytes = self.free_mask_bytes.saturating_add(bytes);
        self.free_masks
            .entry(evicted.alloc)
            .or_default()
            .push(FreeMask {
                texture: evicted.texture,
                view: evicted.view,
                bind_group: evicted.bind_group,
                last_frame: self.frame,
                bytes,
            });
    }

    /// Trims idle MSAA scratch textures and recycled mask textures so memory drops when paths stop
    /// changing.
    pub(crate) fn end_frame_scratch(&mut self) {
        let current = self.frame;
        self.msaa_scratch.retain(|_, entry| {
            let keep = current.saturating_sub(entry.last_frame) <= SCRATCH_IDLE_FRAMES;
            if !keep {
                self.msaa_scratch_bytes = self.msaa_scratch_bytes.saturating_sub(entry.bytes);
            }
            keep
        });
        while self.msaa_scratch_bytes > MSAA_SCRATCH_BUDGET {
            let Some(oldest) = self
                .msaa_scratch
                .iter()
                .filter(|(_, e)| e.last_frame != current)
                .min_by_key(|(_, e)| e.last_frame)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some(removed) = self.msaa_scratch.remove(&oldest) {
                self.msaa_scratch_bytes = self.msaa_scratch_bytes.saturating_sub(removed.bytes);
            }
        }

        self.free_masks.retain(|_, entries| {
            entries.retain(|entry| {
                let keep = current.saturating_sub(entry.last_frame) <= SCRATCH_IDLE_FRAMES;
                if !keep {
                    self.free_mask_bytes = self.free_mask_bytes.saturating_sub(entry.bytes);
                }
                keep
            });
            !entries.is_empty()
        });
    }

    /// The bind group (mask texture and sampler) and active normalized UV upper bound for `mask`,
    /// recording its rasterization into `encoder` if it is new.
    pub(crate) fn bind_group_into(
        &mut self,
        context: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        mask: &PathMask,
        samples: u32,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Option<(wgpu::BindGroup, [f32; 2])> {
        let key = mask.key(samples);
        if let Some(found) = self.masks.get_mut(&key)
            && (Arc::ptr_eq(&found.polygons, &mask.polygons) || *found.polygons == *mask.polygons)
        {
            found.stamp.touch(self.frame, self.now);
            return Some((found.bind_group.clone(), found.uv_max));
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
        let alloc = (bucket_side(tex_w, limit), bucket_side(tex_h, limit));
        let uv_max = [tex_w as f32 / alloc.0 as f32, tex_h as f32 / alloc.1 as f32];

        let (texture, view, bind_group) = self.acquire_mask_target(context, alloc, layout, sampler);
        let (samples_view, stencil_view) = self.msaa_views(context, alloc, samples);
        let (vertex_buffer, vertex_offset, vertex_len) = self.stage_vertices(context, &triangles);
        let frame_group = self.viewport_group(context, alloc);

        let even_odd = mask.rule == FillRule::EvenOdd;
        self.pipeline(context, Step::Stencil { even_odd, samples });
        self.pipeline(context, Step::Cover { samples });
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
            pass.set_scissor_rect(0, 0, tex_w, tex_h);
            pass.set_bind_group(0, &frame_group, &[]);
            pass.set_pipeline(&self.pipelines[&Step::Stencil { even_odd, samples }]);
            pass.set_vertex_buffer(
                0,
                vertex_buffer.slice(vertex_offset..vertex_offset + vertex_len),
            );
            pass.draw(0..triangles.len() as u32, 0..1);
            pass.set_pipeline(&self.pipelines[&Step::Cover { samples }]);
            pass.set_stencil_reference(0);
            pass.draw(0..3, 0..1);
        }
        let stamp = Stamp::new(
            self.frame,
            self.now,
            u64::from(alloc.0) * u64::from(alloc.1),
        );
        self.masks.insert(
            key,
            Mask {
                stamp,
                polygons: mask.polygons.clone(),
                texture,
                view,
                bind_group: bind_group.clone(),
                alloc,
                uv_max,
            },
        );
        Some((bind_group, uv_max))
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
        let group = self
            .bind_group_into(context, &mut encoder, mask, samples, layout, sampler)
            .map(|(group, _)| group);
        {
            elg_core::elg_zone!("gpu submit: path mask");

            context.queue.submit([encoder.finish()]);
        }
        self.end_submission();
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
        let frame = self.frame;
        let now = self.now;
        let expired: Vec<MaskKey> = self
            .masks
            .iter()
            .filter(|(_, m)| m.stamp.frame != frame && now - m.stamp.last_used > 5.0)
            .map(|(k, _)| k.clone())
            .collect();
        let count = expired.len();
        for key in expired {
            if let Some(evicted) = self.masks.remove(&key) {
                self.recycle_mask(evicted);
            }
        }
        count
    }

    fn idle(&self) -> Vec<Idle> {
        idle_of_map(&self.masks, |mask| mask.stamp, self.frame)
    }

    fn release(&mut self, ids: &std::collections::HashSet<u64>) {
        let frame = self.frame;
        let to_remove: Vec<MaskKey> = self
            .masks
            .iter()
            .filter(|(k, m)| {
                m.stamp.frame != frame && ids.contains(&crate::gpu::retention::key_id(k))
            })
            .map(|(k, _)| k.clone())
            .collect();
        for key in to_remove {
            if let Some(evicted) = self.masks.remove(&key) {
                self.recycle_mask(evicted);
            }
        }
    }
}
