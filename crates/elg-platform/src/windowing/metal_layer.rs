//! The layer that a Metal surface is made from, made on the thread of the window.
//!
//! A surface is made from the layer of the window's view, and macOS lets only the main thread, where the window is,
//! touch a view: the render thread that makes the surface cannot reach the layer through the handle of the view
//! (it stopped with "can only access NSView on the main thread"). The layer is made here, once for a window, as the
//! window is made, which is on its thread: the view's own layer is not a Metal layer, so one is added to it as a
//! sublayer of the size of the view each time it is asked for, and asking again would lay another over the one that
//! is drawn in. The render thread makes the surface from it, as often as the surface is lost. A Core Animation layer
//! may be used from any thread.

use elg_render::gpu::SurfaceSource;
use raw_window_handle::RawWindowHandle;

#[cfg(target_os = "macos")]
pub(super) fn source_of(window: RawWindowHandle) -> Option<SurfaceSource> {
    use std::sync::Arc;

    let RawWindowHandle::AppKit(handle) = window else {
        return None;
    };

    // SAFETY: the view is that of the window that the handle names, and this is the thread of the window.
    let layer = unsafe { raw_window_metal::Layer::from_ns_view(handle.ns_view) };

    Some(Arc::new(move |instance: &wgpu::Instance| {
        let pointer = layer.as_ptr().as_ptr();

        // SAFETY: the layer is kept by this, and the surface keeps it as well.
        unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(pointer))
        }
    }))
}

#[cfg(not(target_os = "macos"))]
pub(super) fn source_of(_: RawWindowHandle) -> Option<SurfaceSource> {
    None
}
