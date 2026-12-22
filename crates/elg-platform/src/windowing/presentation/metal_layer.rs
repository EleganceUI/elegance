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

/// The layer of a window and how the render thread makes the surface of the window from it.
pub(in crate::windowing) struct MetalLayer {
    pub(in crate::windowing) source: SurfaceSource,
    #[cfg(target_os = "macos")]
    layer: raw_window_metal::Layer,
}

impl MetalLayer {
    /// Makes the images of the window be shown in the transaction of Core Animation that the thread of the window
    /// commits, with what AppKit changes of the window in it (`presentsWithTransaction`), or on their own again. While
    /// they are, an image is shown only when the thread of the window presents it: the render thread hands its images
    /// over (`Window::frames_in_step`). Called on the main thread.
    pub(in crate::windowing) fn present_with_window(&self, with_window: bool) {
        #[cfg(target_os = "macos")]
        {
            use objc2::msg_send;
            use objc2::runtime::AnyObject;

            // SAFETY: the pointer is the `CAMetalLayer` that this keeps, and the property takes a `BOOL`.
            unsafe {
                let layer: &AnyObject = &*self.layer.as_ptr().as_ptr().cast::<AnyObject>();
                let _: () = msg_send![layer, setPresentsWithTransaction: with_window];
            }
        }

        #[cfg(not(target_os = "macos"))]
        let _ = with_window;
    }
}

#[cfg(target_os = "macos")]
pub(in crate::windowing) fn layer_of(window: RawWindowHandle) -> Option<MetalLayer> {
    use std::sync::Arc;

    let RawWindowHandle::AppKit(handle) = window else {
        return None;
    };

    // SAFETY: the view is that of the window that the handle names, and this is the thread of the window.
    let layer = unsafe { raw_window_metal::Layer::from_ns_view(handle.ns_view) };

    keep_images_at_their_size(&layer);

    let made = layer.clone();
    let source: SurfaceSource = Arc::new(move |instance: &wgpu::Instance| {
        let pointer = made.as_ptr().as_ptr();

        // SAFETY: the layer is kept by this, and the surface keeps it as well.
        unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(pointer))
        }
    });

    Some(MetalLayer { source, layer })
}

/// Shows an image that is not the size of the layer at its own size, from the top left corner, and not stretched to the
/// layer (`contentsGravity`, which is `resize` by default). An image of the size before a change is then shown as it
/// was drawn, with the edge of the new size empty for as long as it is up, where stretched it would sway at every
/// change of the size. The images of a window being resized are shown in step with its size, which leaves this for the
/// few that are not.
#[cfg(target_os = "macos")]
fn keep_images_at_their_size(layer: &raw_window_metal::Layer) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSString;

    #[link(name = "QuartzCore", kind = "framework")]
    unsafe extern "C" {
        static kCAGravityTopLeft: &'static NSString;
    }

    // SAFETY: the pointer is the `CAMetalLayer` that the caller keeps; the property takes one of the gravities of Core
    // Animation, which the static is.
    unsafe {
        let layer: &AnyObject = &*layer.as_ptr().as_ptr().cast::<AnyObject>();
        let _: () = msg_send![layer, setContentsGravity: kCAGravityTopLeft];
    }
}

#[cfg(not(target_os = "macos"))]
pub(in crate::windowing) fn layer_of(_: RawWindowHandle) -> Option<MetalLayer> {
    None
}
