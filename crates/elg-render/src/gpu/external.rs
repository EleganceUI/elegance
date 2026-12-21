//! A texture that a producer made in GPU memory and a platform imported, which the renderer draws
//! like the converted picture of a video: it is copied into the image of its source, on the GPU.

use crate::display::{
    ExternalFrame, ExternalImporter, ReleaseDelivery, ReleaseStatus, importer, set_importer,
};
use crate::gpu::GpuContext;
use std::any::Any;
use std::sync::{Arc, Mutex};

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
    /// `generation` is that of the device the texture was made for ([`GpuContext::generation`]): an
    /// importer keeps it from the context it was made for.
    pub fn new(
        generation: u64,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        retire: Retire,
    ) -> Self {
        Self {
            width: texture.width(),
            height: texture.height(),
            texture,
            view,
            generation,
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

/// What makes the importer of a platform for the device that the renderer has: the render thread
/// asks it when it has a device, and again when it has a new one. The platform sets it, once, before
/// the app runs.
pub trait ExternalBackend: Send + Sync {
    /// The importer for `context`: one that answers `Unsupported` when the device cannot import what
    /// the platform hands over, or none where there is nothing to import.
    fn importer_for(&self, context: &GpuContext) -> Option<Arc<dyn ExternalImporter>>;

    /// Opens the device for `adapter` itself, with what its importer needs enabled that wgpu does not
    /// enable, or none to have the context open it as it does without a backend. An error is as
    /// good as none: the context then opens the device as usual.
    fn open_device(
        &self,
        _adapter: &wgpu::Adapter,
        _descriptor: &wgpu::DeviceDescriptor<'_>,
    ) -> Option<Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError>> {
        None
    }

    /// Told of each device that a context makes, before anything is made with it: what the backend gives every
    /// device of its graphics API (the shaders of Direct3D 12 that Elegance ships compiled) is given here.
    fn device_made(&self, _adapter: &wgpu::Adapter, _device: &wgpu::Device) {}

    /// Gives `device` the compiled shaders that [`ExternalBackend::stored_shaders`] read out of a
    /// device of an earlier run (`data`, none when nothing was kept), for a graphics API whose
    /// pipelines wgpu keeps no cache of (DX12), and says whether the backend keeps them for this
    /// device. The data was checked against the adapter, driver and versions it was made for before
    /// it got here; data that the backend cannot read is ignored.
    fn keeps_shaders(
        &self,
        _adapter: &wgpu::Adapter,
        _device: &wgpu::Device,
        _data: Option<&[u8]>,
    ) -> bool {
        false
    }

    /// The compiled shaders of `device` to keep for a later run, where
    /// [`ExternalBackend::keeps_shaders`] said that the backend keeps them.
    fn stored_shaders(&self, _adapter: &wgpu::Adapter, _device: &wgpu::Device) -> Option<Vec<u8>> {
        None
    }
}

static BACKEND: Mutex<Option<Arc<dyn ExternalBackend>>> = Mutex::new(None);

/// Sets the backend of the process, or takes it away.
pub fn set_external_backend(backend: Option<Arc<dyn ExternalBackend>>) {
    *BACKEND.lock().unwrap_or_else(|e| e.into_inner()) = backend;
}

/// Tells the backend of the process, if there is one, of a device that a context made.
pub(crate) fn device_made(adapter: &wgpu::Adapter, device: &wgpu::Device) {
    if let Some(backend) = backend() {
        backend.device_made(adapter, device);
    }
}

/// The backend of the process, if there is one.
pub(crate) fn backend() -> Option<Arc<dyn ExternalBackend>> {
    BACKEND.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The device that the backend of the process opens for `adapter`, if there is a backend and it
/// opens one: for the context, which opens a device as usual otherwise.
pub(crate) fn open_device(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor<'_>,
) -> Option<(wgpu::Device, wgpu::Queue)> {
    let backend = BACKEND.lock().unwrap_or_else(|e| e.into_inner()).clone()?;

    backend.open_device(adapter, descriptor)?.ok()
}

/// Makes the importer for the device of `context`, which is the one that frames are imported
/// with from now, and returns it for the renderer to withdraw when it ends. None without a backend.
pub fn announce_importer(context: &GpuContext) -> Option<Arc<dyn ExternalImporter>> {
    let backend = BACKEND.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let made = backend.importer_for(context);

    set_importer(made.clone());

    made
}

/// Takes `own` away as the importer of the process, if it still is: another renderer may have made
/// the importer since.
pub fn withdraw_importer(own: &Arc<dyn ExternalImporter>) {
    if importer().is_some_and(|current| Arc::ptr_eq(&current, own)) {
        set_importer(None);
    }
}
