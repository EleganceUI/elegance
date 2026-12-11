//! A texture that a producer made in GPU memory and a platform imported, which the renderer draws
//! like the converted picture of a video: it is copied into the image of its source, on the GPU.

use crate::display::{ExternalFrame, ReleaseDelivery, ReleaseStatus};
use crate::gpu::GpuContext;
use std::any::Any;
use std::sync::Mutex;

/// What gives the memory back, when the frame is let go of. It runs on any thread, and does not
/// block.
pub type Retire = Box<dyn FnOnce(ReleaseDelivery) + Send>;

/// An imported frame as a texture of the device of the renderer.
///
/// A platform makes one from the memory the producer handed over, and says in `retire` what is done
/// when the frame is let go of: the release is then delivered, with what the platform adds.
pub struct ImportedTexture {
    /// The texture, kept so that it lives as long as what draws from it.
    texture: wgpu::Texture,
    /// The view the renderer reads, in the format that the frame was made in, with colour read as
    /// sRGB.
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
    /// The device it was imported for: a frame of a device that was replaced cannot be drawn.
    generation: u64,
    retire: Mutex<Option<Retire>>,
}

impl ImportedTexture {
    pub fn new(
        context: &GpuContext,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        retire: Retire,
    ) -> Self {
        Self {
            width: texture.width(),
            height: texture.height(),
            texture,
            view,
            generation: context.generation(),
            retire: Mutex::new(Some(retire)),
        }
    }

    /// Whether the texture was made for the device that `context` has now.
    pub fn is_current(&self, context: &GpuContext) -> bool {
        self.generation == context.generation()
    }
}

impl std::fmt::Debug for ImportedTexture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportedTexture")
            .field("size", &(self.width, self.height))
            .field("format", &self.texture.format())
            .finish()
    }
}

impl ExternalFrame for ImportedTexture {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn retire(self: Box<Self>, release: ReleaseDelivery) {
        let retire = self.retire.lock().unwrap_or_else(|e| e.into_inner()).take();

        match retire {
            Some(retire) => retire(release),
            None => release.deliver(ReleaseStatus::InternalError, None),
        }
    }
}
