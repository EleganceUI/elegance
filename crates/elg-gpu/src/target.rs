//! Images the renderer draws into, and reading them back.

use crate::GpuContext;

/// The format everything is drawn in: 8-bit with an sRGB view, so shaders output linear colour and
/// the hardware encodes it, and blending happens on decoded (linear) values.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The sRGB view format of [`TARGET_FORMAT`], used for rendering.
pub const TARGET_VIEW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// An offscreen image that can be drawn into and read back.
pub struct Target {
    /// The texture.
    pub texture: wgpu::Texture,
    /// A view that renders through the sRGB encoding.
    pub view: wgpu::TextureView,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl Target {
    /// A transparent offscreen image of the given size in pixels.
    pub fn offscreen(context: &GpuContext, width: u32, height: u32) -> Self {
        let texture = context.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[TARGET_VIEW_FORMAT],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(TARGET_VIEW_FORMAT),
            ..Default::default()
        });
        Self {
            texture,
            view,
            width: width.max(1),
            height: height.max(1),
        }
    }

    /// The pixels as sRGB-encoded RGBA bytes, rows from the top, blocking until the GPU is done.
    pub fn read_pixels(&self, context: &GpuContext) -> Vec<u8> {
        let row_bytes = self.width as usize * 4;
        let padded = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        let buffer = context.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded * self.height as usize) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded as u32),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        context.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| {
            result.expect("mapping the readback buffer")
        });
        context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("waiting for the GPU");
        let mapped = slice.get_mapped_range().expect("reading the mapped range");
        let mut pixels = Vec::with_capacity(row_bytes * self.height as usize);
        for row in mapped.chunks(padded).take(self.height as usize) {
            pixels.extend_from_slice(&row[..row_bytes]);
        }
        pixels
    }
}
