//! Images the renderer draws into, and reading them back.

use crate::gpu::GpuContext;

/// The format everything is drawn in: 8-bit sRGB. Shaders output linear colour, the hardware
/// encodes it on write and decodes it when blending, so blending happens in linear light.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// An offscreen image that can be drawn into and read back.
pub struct Target {
    pub texture: wgpu::Texture,
    /// A view for rendering into the texture.
    pub view: wgpu::TextureView,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// How long a readback waits for the GPU before it gives up.
const READBACK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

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
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            width: width.max(1),
            height: height.max(1),
        }
    }

    /// The pixels as sRGB-encoded RGBA bytes, rows from the top, blocking until the GPU is done. All
    /// zeros when it cannot be read: the device is lost, or does not answer in ten seconds.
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
        {
            elg_core::elg_zone!("gpu submit: target");

            context.submit([encoder.finish()]);
        }
        context.checkpoint(format_args!("a readback of a target"));
        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();

        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result.is_ok());
        });

        // The answer comes from whichever poll of the device takes it, which may be one of another
        // thread, so it is waited for until it is here. A device that is lost, or that does not
        // answer in `READBACK_TIMEOUT`, gives a black picture, and the context has counted the loss.
        let deadline = std::time::Instant::now() + READBACK_TIMEOUT;
        let blank = || vec![0; row_bytes * self.height as usize];

        let mapped_ok = loop {
            let _ = context.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_millis(100)),
            });

            match receiver.try_recv() {
                Ok(answer) => break answer,
                Err(std::sync::mpsc::TryRecvError::Empty)
                    if !context.errors().device_lost() && std::time::Instant::now() < deadline => {}
                Err(_) => break false,
            }
        };

        if !mapped_ok {
            buffer.destroy();
            return blank();
        }

        let Ok(mapped) = slice.get_mapped_range() else {
            buffer.destroy();
            return blank();
        };
        let mut pixels = Vec::with_capacity(row_bytes * self.height as usize);
        for row in mapped.chunks(padded).take(self.height as usize) {
            pixels.extend_from_slice(&row[..row_bytes]);
        }
        drop(mapped);
        buffer.unmap();
        buffer.destroy();
        pixels
    }
}
