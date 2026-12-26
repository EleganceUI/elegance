//! Shared GPU image importer helpers across Vulkan, Metal, and Direct3D 12: serialized LIFO error
//! scopes, refusing importers, release worker threads, format/extent validation, and wgpu texture
//! descriptors.

use elg_render::display::{
    ExternalFrame, ExternalImporter, GpuImageError, GpuImageFormat, ImportRequest,
};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

/// Error scopes around HAL texture wrapping/viewing, serialized per device and popped in strict
/// LIFO order both on completion and on early drop/unwind.
pub(super) struct Scopes<'a> {
    // Declared before `_lock` so guards always drop while the device lock is still held.
    guards: Vec<wgpu::ErrorScopeGuard>,
    _lock: MutexGuard<'a, ()>,
}

impl<'a> Scopes<'a> {
    pub fn push(device: &wgpu::Device, lock: &'a Mutex<()>) -> Self {
        let _lock = lock.lock().unwrap_or_else(|e| e.into_inner());
        let guards = vec![
            device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
            device.push_error_scope(wgpu::ErrorFilter::Validation),
            device.push_error_scope(wgpu::ErrorFilter::Internal),
        ];

        Self { guards, _lock }
    }

    pub fn finish(mut self) -> Result<(), GpuImageError> {
        let mut failed = false;

        while let Some(scope) = self.guards.pop() {
            let mut future = std::pin::pin!(scope.pop());
            let mut context = Context::from_waker(Waker::noop());
            if !matches!(future.as_mut().poll(&mut context), Poll::Ready(None)) {
                failed = true;
            }
        }

        if failed {
            Err(GpuImageError::ImportFailed)
        } else {
            Ok(())
        }
    }
}

impl Drop for Scopes<'_> {
    fn drop(&mut self) {
        while self.guards.pop().is_some() {}
    }
}

/// Validates imported frame dimensions against `max_dimension` and returns the 2D `Extent3d`.
pub(super) fn check_extent(
    width: u32,
    height: u32,
    max_dimension: u32,
) -> Result<wgpu::Extent3d, GpuImageError> {
    if width == 0 || height == 0 || width > max_dimension || height > max_dimension {
        return Err(GpuImageError::InvalidArgument);
    }

    Ok(wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    })
}

/// Returns `(linear_format, srgb_view_format)` for an imported [`GpuImageFormat`].
pub(super) fn wgpu_formats(format: GpuImageFormat) -> (wgpu::TextureFormat, wgpu::TextureFormat) {
    match format {
        GpuImageFormat::Rgba8 => (
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        ),
        GpuImageFormat::Bgra8 => (
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        ),
    }
}

/// Standard `wgpu::TextureDescriptor` for an imported external GPU image.
pub(super) fn texture_descriptor<'a>(
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
    view_formats: &'a [wgpu::TextureFormat],
) -> wgpu::TextureDescriptor<'a> {
    wgpu::TextureDescriptor {
        label: Some("gpu image"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        texture_binding_view_dimension: None,
        view_formats,
    }
}

/// Creates the sRGB sampling view over an imported texture.
pub(super) fn srgb_view(
    texture: &wgpu::Texture,
    srgb_format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(srgb_format),
        ..Default::default()
    })
}

/// The importer of a device that cannot import this payload.
pub(super) struct Refuses(pub GpuImageError);

impl ExternalImporter for Refuses {
    fn import(&self, _: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        Err(self.0)
    }
}

/// A frame's end: waits for the GPU and delivers the release.
pub(super) type Work = Box<dyn FnOnce() + Send>;

/// Starts the thread that runs the works, until the last sender is dropped: the thread that lets go
/// of the last reference to a frame must not wait for the GPU.
pub(super) fn spawn(name: &str) -> std::io::Result<Sender<Work>> {
    let (sender, receiver) = channel::<Work>();

    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            for work in receiver {
                // A work that fails badly is one frame's release, and not the thread's end: its
                // delivery says that synchronization failed as it drops.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            }
        })?;

    Ok(sender)
}
