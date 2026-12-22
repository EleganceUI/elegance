use crate::{Bridge, Error};
use wgpu::util::DeviceExt;

/// Attachments for a pass rendering into the bridge's private output texture.
/// The output is always stored, or resolved from `multisample` when supplied.
#[derive(Default)]
pub struct RenderPassOptions<'a> {
    pub label: Option<&'a str>,
    /// RGB is written to the UNORM target as supplied (sRGB-encoded, straight alpha).
    pub clear: wgpu::Color,
    /// Optional multisampled color attachment; it resolves directly into the output.
    pub multisample: Option<&'a wgpu::TextureView>,
    pub depth_stencil: Option<wgpu::RenderPassDepthStencilAttachment<'a>>,
}

/// Lazily cached attachments for [`RenderFrame::render_pass_with`].
///
/// Dimensions and color format follow the frame's private output. Resources are
/// reused until dimensions, color format, or device change; no output handles
/// are retained or exposed. Construction does not allocate GPU resources.
///
/// Use the same sample count and depth/stencil format in your render pipeline.
/// Unsupported sample counts and formats are reported through wgpu validation
/// when first used. Depth is cleared to 1, stencil to 0, and both are discarded
/// after each pass. Use [`RenderFrame::render_pass`] for custom attachment ops.
pub struct RenderAttachments {
    sample_count: u32,
    depth_format: Option<wgpu::TextureFormat>,
    cached: Option<CachedAttachments>,
}

struct CachedAttachments {
    device: wgpu::Device,
    size: wgpu::Extent3d,
    color_format: wgpu::TextureFormat,
    multisample: Option<wgpu::TextureView>,
    depth_stencil: Option<wgpu::TextureView>,
}

impl RenderAttachments {
    pub fn new(sample_count: u32, depth_format: Option<wgpu::TextureFormat>) -> Self {
        Self {
            sample_count,
            depth_format,
            cached: None,
        }
    }

    fn prepare(&mut self, device: &wgpu::Device, target: &wgpu::Texture) {
        let size = target.size();
        let color_format = target.format();
        if self.cached.as_ref().is_some_and(|cached| {
            cached.device == *device && cached.size == size && cached.color_format == color_format
        }) {
            return;
        }
        let attachment = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: self.sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    texture_binding_view_dimension: None,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        self.cached = Some(CachedAttachments {
            device: device.clone(),
            size,
            color_format,
            // Also let wgpu validate a sample count of zero rather than silently
            // treating it as single-sampled.
            multisample: (self.sample_count != 1)
                .then(|| attachment("shared frame MSAA", color_format)),
            depth_stencil: self
                .depth_format
                .map(|format| attachment("shared frame depth/stencil", format)),
        });
    }

    fn depth_stencil_ops(&self) -> (Option<wgpu::Operations<f32>>, Option<wgpu::Operations<u32>>) {
        let format = self.depth_format;
        (
            format
                .filter(wgpu::TextureFormat::has_depth_aspect)
                .map(|_| wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
            format
                .filter(wgpu::TextureFormat::has_stencil_aspect)
                .map(|_| wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0),
                    store: wgpu::StoreOp::Discard,
                }),
        )
    }
}

/// Restricted recording access to one shared GPU frame.
///
/// The destination texture, views, command encoder and command buffer are private:
/// they cannot be retained and used after publication. Render passes are scoped
/// to callbacks, and the bridge alone finishes and submits the encoder.
///
/// Destination handles cannot escape through the safe API:
/// ```compile_fail
/// use eleganceui_wgpu::{wgpu, RenderFrame};
/// fn steal_target(frame: &mut RenderFrame<'_>) -> wgpu::Texture {
///     frame.target.clone()
/// }
/// ```
/// Nor can the encoder be taken out and submitted later:
/// ```compile_fail
/// use eleganceui_wgpu::RenderFrame;
/// fn steal_encoder(frame: &mut RenderFrame<'_>) {
///     frame.encoder.finish();
/// }
/// ```
pub struct RenderFrame<'a> {
    device: &'a wgpu::Device,
    encoder: &'a mut wgpu::CommandEncoder,
    target: &'a wgpu::Texture,
    staging_belt: &'a mut wgpu::util::StagingBelt,
    drew: bool,
}

impl RenderFrame<'_> {
    pub fn size(&self) -> wgpu::Extent3d {
        self.target.size()
    }

    /// Stage a CPU-to-GPU buffer update before subsequent passes in this frame.
    /// The buffer must belong to the bridge's device and allow `COPY_DST`; both `offset` and
    /// `data.len()` must be multiples of [`wgpu::COPY_BUFFER_ALIGNMENT`] (4 bytes). wgpu
    /// validates alignment, bounds and usage; this never maps image pixels.
    pub fn write_buffer(&mut self, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let len = data.len() as u64;
        if offset.is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
            && len.is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
            && let Some(size) = std::num::NonZeroU64::new(len)
        {
            let mut view = self
                .staging_belt
                .write_buffer(self.encoder, buffer, offset, size);
            view.copy_from_slice(data);
            return;
        }

        // Unaligned offset/length: fall back to a transient copy so wgpu reports its standard
        // validation error without panicking inside `StagingBelt`.
        let staging = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("shared frame buffer update"),
                contents: data,
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        self.encoder
            .copy_buffer_to_buffer(&staging, 0, buffer, offset, len);
    }

    /// Record a pass using lazily sized, reusable MSAA and depth/stencil attachments.
    /// The shared output is always stored (resolved when multisampling).
    /// Pipeline compatibility and invalid configurations use wgpu validation.
    pub fn render_pass_with(
        &mut self,
        attachments: &mut RenderAttachments,
        clear: wgpu::Color,
        encode: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) {
        attachments.prepare(self.device, self.target);
        let cached = attachments.cached.as_ref().unwrap();
        let (depth_ops, stencil_ops) = attachments.depth_stencil_ops();
        self.render_pass(
            RenderPassOptions {
                clear,
                multisample: cached.multisample.as_ref(),
                depth_stencil: cached.depth_stencil.as_ref().map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops,
                        stencil_ops,
                    }
                }),
                ..Default::default()
            },
            encode,
        );
    }

    /// Record a color pass without exposing the shared output or its encoder.
    /// A multisample/depth attachment, if supplied, must have matching dimensions
    /// and sample count. Invalid combinations are reported through wgpu validation.
    pub fn render_pass(
        &mut self,
        options: RenderPassOptions<'_>,
        encode: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) {
        self.drew = true;
        let view = self.target.create_view(&Default::default());
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: options.label,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: options.multisample.unwrap_or(&view),
                depth_slice: None,
                resolve_target: options.multisample.map(|_| &view),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(options.clear),
                    store: if options.multisample.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })],
            depth_stencil_attachment: options.depth_stencil,
            ..Default::default()
        });
        encode(&mut pass);
    }
}

impl Bridge {
    /// Draws a frame and publishes it, without the drawing getting the texture of the frame or its
    /// encoder. Make resources with [`device`](Bridge::device); `render_raw` is for what the
    /// restricted [`RenderFrame`] cannot do.
    pub fn render(&mut self, encode: impl FnOnce(&mut RenderFrame<'_>)) -> Result<(), Error> {
        let mut encode = Some(encode);
        let staging_belt = &mut self.staging_belt;

        // SAFETY: RenderFrame exposes neither the destination nor its encoder. Supplied attachments
        // and buffers are the caller's; passes cannot finish or submit the encoder.
        let result = self.engine.render(&mut |device, encoder, target| {
            if let Some(encode) = encode.take() {
                let mut frame = RenderFrame {
                    device,
                    encoder,
                    target,
                    staging_belt,
                    drew: false,
                };
                encode(&mut frame);
                if !frame.drew {
                    frame.render_pass(
                        RenderPassOptions {
                            label: Some("shared frame fallback clear"),
                            clear: wgpu::Color::TRANSPARENT,
                            ..Default::default()
                        },
                        |_| {},
                    );
                }
                staging_belt.finish();
            }
        });

        self.staging_belt.recall();

        result
    }
}
