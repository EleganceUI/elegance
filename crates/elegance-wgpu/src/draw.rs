//! The frames that the bridge makes without the caller touching the texture of the frame.

use crate::{Bridge, Error};

impl Bridge {
    /// Copies mip 0 of `source`, a texture of this device of the size and the format of the frames,
    /// single-sampled and with `COPY_SRC`, into a new frame and publishes it: a copy on the GPU.
    pub fn copy_from(&mut self, source: &wgpu::Texture) -> Result<(), Error> {
        let config = *self.config();

        if source.size() != config.extent()
            || source.dimension() != wgpu::TextureDimension::D2
            || source.format() != config.format
            || source.sample_count() != 1
            || !source.usage().contains(wgpu::TextureUsages::COPY_SRC)
        {
            return Err(Error::InvalidConfig);
        }

        // SAFETY: the destination is used inside the closure only.
        unsafe {
            self.render_raw(|_, encoder, target| {
                encoder.copy_texture_to_texture(
                    source.as_image_copy(),
                    target.as_image_copy(),
                    config.extent(),
                );
            })
        }
    }

    /// Publishes a frame of one colour, as it is written to the texture (sRGB-encoded, with straight
    /// alpha).
    pub fn clear_color(&mut self, color: wgpu::Color) -> Result<(), Error> {
        // SAFETY: the destination is used inside the closure only.
        unsafe {
            self.render_raw(|_, encoder, target| {
                let view = target.create_view(&Default::default());
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
            })
        }
    }
}
