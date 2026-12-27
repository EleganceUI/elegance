//! Frames of video on the GPU: their planes uploaded and turned into colour, one image for each
//! source, kept only while windows draw them.

use crate::display::{PixelFormat, VideoFrame, YuvMatrix};
use crate::gpu::external::ImportedTexture;
use crate::gpu::{Blit, GpuContext, Limits, Stamp, TARGET_FORMAT, Target, evict};
use elg_core::log_error;
use std::collections::HashMap;

/// How long a source's textures may go undrawn before they are released, in seconds.
const MAX_AGE: f64 = 5.0;

/// How many bytes of video textures that the frame being drawn does not need may be kept.
const SPARE_BUDGET: u64 = 128 << 20;

/// The parameters of the conversion shader.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    pixel_format: u32,
    width: u32,
    height: u32,
    padding: u32,
    yuv_coeffs: [f32; 4],
    range_params: [f32; 4],
}

/// What one source's frames are kept in: the planes they are uploaded to and the image they are
/// turned into.
struct Entry {
    stamp: Stamp,
    size: (u32, u32),
    format: PixelFormat,
    planes: Vec<wgpu::Texture>,
    views: Vec<wgpu::TextureView>,
    image: Target,
    /// The frame that `image` shows.
    frame_id: Option<u64>,
    /// How the image is bound for drawing, once it has been.
    bind_group: Option<wgpu::BindGroup>,
    bytes: u64,
    /// Whether the frames of the source are in GPU memory, and so there are no planes.
    in_gpu_memory: bool,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.image.texture.destroy();
        for plane in &self.planes {
            plane.destroy();
        }
    }
}

struct Shared {
    pipeline: wgpu::RenderPipeline,
    group_layout: wgpu::BindGroupLayout,
    /// Bound for the planes a format does not have.
    unused: wgpu::TextureView,
}

/// The images of the video sources that windows draw.
#[derive(Default)]
pub struct VideoTextures {
    shared: Option<Shared>,
    entries: HashMap<u64, Entry>,
    frame: u64,
    now: f64,
    too_large_logged: bool,
    /// Copies the frames that are in GPU memory into the images of their sources.
    blit: Blit,
}

/// The size and texture format of each plane a frame is uploaded to, with the bytes it takes from
/// the frame, in order.
fn planes(format: PixelFormat, width: u32, height: u32) -> Vec<(wgpu::TextureFormat, u32, u32)> {
    let (chroma_w, chroma_h) = (width.div_ceil(2), height.div_ceil(2));

    match format {
        PixelFormat::Bgra => vec![(wgpu::TextureFormat::Bgra8Unorm, width, height)],
        PixelFormat::Nv12 => vec![
            (wgpu::TextureFormat::R8Unorm, width, height),
            (wgpu::TextureFormat::Rg8Unorm, chroma_w, chroma_h),
        ],
        PixelFormat::I420 => vec![
            (wgpu::TextureFormat::R8Unorm, width, height),
            (wgpu::TextureFormat::R8Unorm, chroma_w, chroma_h),
            (wgpu::TextureFormat::R8Unorm, chroma_w, chroma_h),
        ],
        PixelFormat::Yuy2 => vec![(wgpu::TextureFormat::Rgba8Unorm, width / 2, height)],
    }
}

fn texel_bytes(format: wgpu::TextureFormat) -> u32 {
    match format {
        wgpu::TextureFormat::R8Unorm => 1,
        wgpu::TextureFormat::Rg8Unorm => 2,
        _ => 4,
    }
}

impl VideoTextures {
    /// Starts a frame: what is used from now on counts as needed by it.
    pub fn begin_frame(&mut self, frame: u64, now: f64) {
        self.frame = frame;
        self.now = now;
    }

    /// Releases the textures of sources no frame has drawn for too long, then the least recently
    /// used while those the frame does not need hold more than the budget.
    pub fn end_frame(&mut self) -> usize {
        let limits = Limits {
            max_age: MAX_AGE,
            budget: SPARE_BUDGET,
        };

        evict(
            &mut self.entries,
            |entry| entry.stamp,
            self.frame,
            self.now,
            limits,
        )
    }

    /// How many sources have textures.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The bytes the textures of all sources hold.
    pub fn bytes(&self) -> u64 {
        self.entries.values().map(|entry| entry.bytes).sum()
    }

    /// The converted image of a source, as the last [`convert`](Self::convert) left it.
    pub fn image(&self, source: u64) -> Option<&Target> {
        self.entries.get(&source).map(|entry| &entry.image)
    }

    /// Makes the pipeline that frames are converted with.
    pub(crate) fn make_pipeline(&mut self, context: &GpuContext) {
        self.shared(context);
    }

    fn shared(&mut self, context: &GpuContext) -> &Shared {
        self.shared.get_or_insert_with(|| {
            let device = &context.device;

            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("video convert"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("../../shaders/common_srgb.wgsl"),
                        "\n",
                        include_str!("../../shaders/video_convert.wgsl"),
                    )
                    .into(),
                ),
            });

            let texture = |binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };

            let group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("video convert"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    texture(1),
                    texture(2),
                    texture(3),
                ],
            });

            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("video convert"),
                bind_group_layouts: &[Some(&group_layout)],
                immediate_size: 0,
            });

            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("video convert"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: TARGET_FORMAT,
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

            let unused = make_texture(context, wgpu::TextureFormat::R8Unorm, 1, 1)
                .create_view(&wgpu::TextureViewDescriptor::default());

            Shared {
                pipeline,
                group_layout,
                unused,
            }
        })
    }

    /// Makes the image of `frame`'s source show `frame`, recording conversion into `encoder`
    /// unless it already does. `None` for a frame that cannot be drawn.
    pub(crate) fn convert_into(
        &mut self,
        context: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &VideoFrame,
    ) -> Option<&Target> {
        if !frame.is_drawable() {
            return None;
        }

        let limit = context.device.limits().max_texture_dimension_2d;

        if frame.width > limit || frame.height > limit {
            if !self.too_large_logged {
                self.too_large_logged = true;

                log_error(&format!(
                    "a video frame of {}x{} pixels is too large to draw",
                    frame.width, frame.height
                ));
            }

            return None;
        }

        // A frame in GPU memory has no pixels to upload: what is there is copied.
        let external = match &frame.external {
            Some(armed) => Some(armed.frame().as_any().downcast_ref::<ImportedTexture>()?),
            None => None,
        };

        // A texture that was imported for another device, or is not the size its frame says it is,
        // is not drawn: the copy would be of what is not the picture.
        if let Some(imported) = external
            && (!imported.is_current(context)
                || (imported.width, imported.height) != (frame.width, frame.height))
        {
            return None;
        }

        self.shared(context);
        self.entry_for(context, frame);

        let (frame_no, now) = (self.frame, self.now);
        let entry = self.entries.get_mut(&frame.source)?;

        entry.stamp.touch(frame_no, now);

        if entry.frame_id != Some(frame.frame_id) {
            match external {
                Some(imported) => {
                    // The whole image, which is the size of the frame: no margin shows.
                    let area = (entry.image.width, entry.image.height);

                    self.blit.draw_into(
                        context,
                        encoder,
                        &imported.view,
                        crate::gpu::blit::BlitTarget {
                            view: &entry.image.view,
                            format: TARGET_FORMAT,
                            area,
                            margin: [0.0; 4],
                        },
                    );

                    entry.frame_id = Some(frame.frame_id);
                }
                None => {
                    upload(context, entry, frame);
                    self.run_into(context, encoder, frame);
                }
            }
        }

        self.entries.get(&frame.source).map(|entry| &entry.image)
    }

    /// Makes the image of `frame`'s source show `frame`, unless it already does. `None` for a frame
    /// that cannot be drawn.
    ///
    /// A source has one image, written over by each new frame. Everything drawn in one call of the
    /// renderer must therefore be drawn from one frame of each source, as the renderer does by
    /// taking the frames once.
    pub fn convert(&mut self, context: &GpuContext, frame: &VideoFrame) -> Option<&Target> {
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("video convert"),
            });
        let ok = self.convert_into(context, &mut encoder, frame).is_some();
        if ok {
            {
                elg_core::elg_zone!("gpu submit: video convert");

                context.submit([encoder.finish()]);
            }
            context.checkpoint(format_args!("a video conversion"));
        }

        ok.then(|| self.entries.get(&frame.source).map(|entry| &entry.image))
            .flatten()
    }

    /// The source's textures, made again when the size or layout of its frames changed.
    fn entry_for(&mut self, context: &GpuContext, frame: &VideoFrame) {
        let size = (frame.width, frame.height);

        let fits = self.entries.get(&frame.source).is_some_and(|entry| {
            entry.size == size
                && entry.format == frame.format
                && entry.in_gpu_memory == frame.external.is_some()
        });

        if fits {
            return;
        }

        // What is in GPU memory has no planes of its own: it is copied into the image.
        let layout = if frame.external.is_some() {
            Vec::new()
        } else {
            planes(frame.format, frame.width, frame.height)
        };

        let planes: Vec<wgpu::Texture> = layout
            .iter()
            .map(|(format, w, h)| make_texture(context, *format, *w, *h))
            .collect();

        let views = planes
            .iter()
            .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()))
            .collect();

        let image = Target::offscreen(context, frame.width, frame.height);

        let plane_bytes: u64 = layout
            .iter()
            .map(|(format, w, h)| u64::from(*w) * u64::from(*h) * u64::from(texel_bytes(*format)))
            .sum();
        let bytes = plane_bytes + u64::from(frame.width) * u64::from(frame.height) * 4;

        self.entries.insert(
            frame.source,
            Entry {
                stamp: Stamp::new(self.frame, self.now, bytes),
                size,
                format: frame.format,
                planes,
                views,
                image,
                frame_id: None,
                bind_group: None,
                bytes,
                in_gpu_memory: frame.external.is_some(),
            },
        );
    }

    /// Records drawing the uploaded planes of the source into its image in `encoder`.
    fn run_into(
        &mut self,
        context: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &VideoFrame,
    ) {
        let shared = self.shared.as_ref().expect("made by convert");
        let Some(entry) = self.entries.get_mut(&frame.source) else {
            return;
        };

        let (y_offset, y_scale, c_scale) = YuvMatrix::range_params(frame.full_range);
        let params = Params {
            pixel_format: match frame.format {
                PixelFormat::Bgra => 0,
                PixelFormat::Nv12 => 1,
                PixelFormat::Yuy2 => 2,
                PixelFormat::I420 => 3,
            },
            width: frame.width,
            height: frame.height,
            padding: 0,
            yuv_coeffs: frame.matrix.coefficients().to_array(),
            range_params: [y_offset, y_scale, c_scale, 0.0],
        };

        let buffer = super::buffer_with_contents(
            &context.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("video convert"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );

        let plane = |index: usize| entry.views.get(index).unwrap_or(&shared.unused);

        let group = context
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("video convert"),
                layout: &shared.group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(plane(0)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(plane(1)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(plane(2)),
                    },
                ],
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("video convert"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &entry.image.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_pipeline(&shared.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }

        entry.frame_id = Some(frame.frame_id);
    }

    /// The image of the frame's source bound for drawing with the quad pipeline, recording
    /// conversion into `encoder` first if its image does not show it.
    pub(crate) fn bind_group_into(
        &mut self,
        context: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frame: &VideoFrame,
        image_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Option<wgpu::BindGroup> {
        self.convert_into(context, encoder, frame)?;

        let entry = self.entries.get_mut(&frame.source)?;

        let group = entry.bind_group.get_or_insert_with(|| {
            context
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("video"),
                    layout: image_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&entry.image.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(sampler),
                        },
                    ],
                })
        });

        Some(group.clone())
    }

    /// The image of the frame's source bound for drawing with the quad pipeline, converting the
    /// frame first if its image does not show it. The layout and sampler are those of the quad
    /// pipeline, which a renderer never changes, so the bind group is made once.
    pub fn bind_group(
        &mut self,
        context: &GpuContext,
        frame: &VideoFrame,
        image_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Option<wgpu::BindGroup> {
        self.convert(context, frame)?;

        let entry = self.entries.get_mut(&frame.source)?;

        let group = entry.bind_group.get_or_insert_with(|| {
            context
                .device
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("video"),
                    layout: image_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&entry.image.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(sampler),
                        },
                    ],
                })
        });

        Some(group.clone())
    }
}

fn make_texture(
    context: &GpuContext,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> wgpu::Texture {
    context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("video plane"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Writes the planes of `frame` into the entry's textures.
fn upload(context: &GpuContext, entry: &mut Entry, frame: &VideoFrame) {
    let layout = planes(frame.format, frame.width, frame.height);
    let mut start = 0_usize;

    for (texture, (format, width, height)) in entry.planes.iter().zip(&layout) {
        let row = (*width * texel_bytes(*format)) as usize;
        let len = row * *height as usize;

        context.queue.write_texture(
            texture.as_image_copy(),
            &frame.pixels[start..start + len],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row as u32),
                rows_per_image: Some(*height),
            },
            wgpu::Extent3d {
                width: *width,
                height: *height,
                depth_or_array_layers: 1,
            },
        );

        start += len;
    }
}
