//! How the desktop window manager of Windows is given the images of a window, so that a window that the person resizes
//! shows each size with the image drawn for it, and no bars of another colour at its edges.
//!
//! A swapchain of the flip model, the only one Direct3D 12 makes, gives its images to the window manager when it likes,
//! and nothing ties them to the size of the window: while the window is resized, the window manager shows the new size
//! with an image of an older one, or none, at the edge. A swapchain of the copy model, which Direct3D 11 makes, copies
//! its image into the window's own surface (its redirection surface), and that the window manager shows with the size
//! that the window has when it was copied. So a window's images go two ways:
//!
//! - As a rule, through a swapchain of the flip model of wgpu, made for a visual of DirectComposition that is laid over
//!   the window (the visual is the platform's, so that it can be taken away), with the latency and the cost of the flip
//!   model.
//! - While Windows runs its modal loop of a move or a resize (`live_resize::in_modal_loop`), the frames that are shown
//!   in step with the window (`Window::hands_frames_over`) are drawn into a texture that Direct3D 11 shares, and the
//!   thread of the window copies each into a swapchain of the copy model of the window and presents it, inside
//!   Windows' handling of the size; the visual is taken away, so that the window's surface shows. The first image that
//!   is presented through wgpu once the loop is over puts the visual back.
//!
//! A see-through window has no redirection surface (winit makes it with `WS_EX_NOREDIRECTIONBITMAP`), and nor does a
//! popup, which is see-through: they keep a swapchain of the window, as other systems do. Where wgpu draws with another
//! API than Direct3D 12, the surface is the window's and its frames go to it.

#[cfg(windows)]
mod win32;

#[cfg(windows)]
pub(in crate::windowing) use win32::Composition;

/// No system but Windows has one: none is made.
#[cfg(not(windows))]
pub(in crate::windowing) enum Composition {}

#[cfg(not(windows))]
impl Composition {
    pub(in crate::windowing) fn new(
        _window: &winit::window::Window,
        _see_through: bool,
    ) -> Option<Self> {
        None
    }

    pub(in crate::windowing) fn source(&self) -> elg_render::gpu::SurfaceSource {
        match *self {}
    }

    pub(in crate::windowing) fn step(&self) -> std::sync::Arc<dyn elg_render::gpu::StepTarget> {
        match *self {}
    }

    pub(in crate::windowing) fn takes_frames(&self) -> bool {
        match *self {}
    }

    pub(in crate::windowing) fn copies_frames(&self) -> bool {
        match *self {}
    }

    pub(in crate::windowing) fn set_stepping(&self, _stepping: bool) {
        match *self {}
    }
}
