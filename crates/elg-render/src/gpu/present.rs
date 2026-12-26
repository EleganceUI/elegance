//! Showing a window's image in the window: a surface made from the window's handle, kept the size of
//! the image, made again when it is lost.

use crate::display::PixelRect;
use crate::gpu::{Blit, GpuContext, SharedBlit, Target};
use elg_core::{Error, log_error};
use std::sync::Arc;
use wgpu::rwh::{RawDisplayHandle, RawWindowHandle};

/// How the surface of a window is made where its handles alone do not do it: the window system lets only the thread
/// that owns the window touch it (macOS does, for the view that a surface is made from), so what the surface is of is
/// made on that thread, and this makes the surface from it, on the thread that draws.
pub type SurfaceSource = Arc<
    dyn Fn(&wgpu::Instance) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError>
        + Send
        + Sync,
>;

/// Where the frames of a window go while they are shown in step with a change that the window system makes to it (a size
/// that the person drags it to), where the window system takes them with the change by another way than the window's
/// surface. The platform makes it: on Windows, a texture shared with Direct3D 11 that the thread of the window copies into
/// a swapchain of the window's own, which the desktop window manager shows with the window's new size, where the
/// surface's swapchain shows its images when it likes.
pub trait StepTarget: Send + Sync {
    /// The window's presenter was made on the device of `context`: what takes long to make for frames that go this way
    /// may be started, so that it is there by the time one is drawn.
    fn prepare(self: Arc<Self>, _context: &GpuContext) {}

    /// A texture of the device of `context`, of at least `size` pixels, to draw a frame in step into, and the format of
    /// the view to draw it through; none where frames cannot go this way with this device (they go to the surface).
    fn texture(
        &self,
        context: &GpuContext,
        size: (u32, u32),
    ) -> Option<(wgpu::Texture, wgpu::TextureFormat)>;

    /// The image that shows `size` of what was drawn into the texture, from its top left corner, once that is
    /// submitted; the thread of the window presents it. None when it cannot be shown.
    fn hand_over(self: Arc<Self>, context: &GpuContext, size: (u32, u32)) -> Option<HeldImage>;

    /// An image was presented through the surface: what shows the surface shows it again. `configured` says that the
    /// surface was configured since the last one, which may have given it a new swapchain.
    fn surface_presented(&self, context: &GpuContext, configured: bool);

    /// Called when the window's presenter is being torn down on the render thread, right before its
    /// `wgpu::Surface` is dropped, so platform resources (such as a DirectComposition visual bound
    /// to the swapchain and any shared copy-model textures) can detach before the device poll.
    fn teardown(&self) {}
}

/// Result of drawing into a [`CustomSwapchain`].
pub enum CustomDraw {
    Ready(HeldImage),
    Skipped,
    SurfaceLost,
}

/// Inputs for [`CustomSwapchain::draw`].
pub struct CustomDrawArgs<'a> {
    pub surface: &'a wgpu::Surface<'static>,
    pub image: &'a Target,
    pub damage: &'a [PixelRect],
    pub margin: [f32; 4],
    pub transparent: bool,
}

/// A platform-managed swapchain that replaces `wgpu::Surface::configure` and
/// `wgpu::Surface::get_current_texture` for a window.
pub trait CustomSwapchain: Send {
    /// Acquires a swapchain image, blits `args.image` into it, submits the work, and returns a
    /// [`HeldImage`] that presents it.
    fn draw(
        &mut self,
        context: &GpuContext,
        blit: &mut Blit,
        args: CustomDrawArgs<'_>,
    ) -> CustomDraw;

    /// Notes that the last [`HeldImage`] returned by [`draw`](Self::draw) was dropped without
    /// being presented.
    fn discarded_held(&mut self);

    /// Waits for in-flight uses of the swapchain and destroys all active and retired swapchains.
    fn clear(&mut self);
}

/// Creates a [`CustomSwapchain`] for a window surface, or returns `None` to use `wgpu::Surface`.
pub type SwapchainMaker = Arc<
    dyn Fn(&GpuContext, &wgpu::Surface<'static>) -> Option<Box<dyn CustomSwapchain>> + Send + Sync,
>;

/// A window as the render thread knows it: the handles a surface is made from, which own nothing.
/// They stay with the presenter, so a surface that is lost can be made again.
///
/// The window belongs to the UI thread, which must destroy it. So the render thread holds no
/// reference to it, only these handles, and the UI thread keeps the window alive until the render
/// thread has dropped every surface made from them: until it has finished removing the window, and
/// until the render thread has stopped.
pub struct RawWindow {
    display: RawDisplayHandle,
    window: RawWindowHandle,
    source: Option<SurfaceSource>,
    step: Option<Arc<dyn StepTarget>>,
    swapchain: Option<SwapchainMaker>,
}

impl std::fmt::Debug for RawWindow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RawWindow")
            .field("display", &self.display)
            .field("window", &self.window)
            .field("source", &self.source.is_some())
            .field("swapchain", &self.swapchain.is_some())
            .finish()
    }
}

impl RawWindow {
    /// The handles of a window.
    ///
    /// # Safety
    ///
    /// The window and its display must stay valid until after every surface made from these handles
    /// has been dropped.
    pub unsafe fn new(display: RawDisplayHandle, window: RawWindowHandle) -> Self {
        Self {
            display,
            window,
            source: None,
            step: None,
            swapchain: None,
        }
    }

    /// The window with where its frames in step go, where that is not its surface.
    pub fn with_step(mut self, step: Option<Arc<dyn StepTarget>>) -> Self {
        self.step = step;

        self
    }

    /// The window with a custom swapchain maker, where the platform manages presentation directly.
    pub fn with_swapchain(mut self, swapchain: Option<SwapchainMaker>) -> Self {
        self.swapchain = swapchain;

        self
    }

    /// The window with how its surface is made, where its handles alone do not do it.
    pub fn with_source(mut self, source: Option<SurfaceSource>) -> Self {
        self.source = source;

        self
    }

    /// A surface for the window, from `instance`.
    ///
    /// # Safety
    ///
    /// The window and its display named by `self` must remain valid until the returned surface is
    /// dropped, and when no [`SurfaceSource`] was set the caller must invoke this from a thread
    /// permitted by the window system to create a surface from the raw handles.
    pub unsafe fn make_surface(
        &self,
        instance: &wgpu::Instance,
    ) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError> {
        if let Some(source) = &self.source {
            return source(instance);
        }

        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(self.display),
            raw_window_handle: self.window,
        };

        // SAFETY: the caller guarantees the handles stay valid for the lifetime of the surface and
        // that surface creation is permitted on this thread.
        unsafe { instance.create_surface_unsafe(target) }
    }
}

// SAFETY: the handles are plain values naming a window; nothing is done with the window itself.
unsafe impl Send for RawWindow {}
// SAFETY: as above.
unsafe impl Sync for RawWindow {}

/// An image of a window that was drawn into the window's surface and not yet given to the window system: the thread
/// of the window gives it ([`present`](Self::present)), so that it is shown in step with a change that the window
/// system makes to the window there (a size that the person drags it to). One that is dropped is not shown.
pub struct HeldImage {
    present: Box<dyn FnOnce() + Send>,
    pixel_size: (u32, u32),
    sequence: u64,
}

impl HeldImage {
    /// An image that `present` gives to the window system, which a presenter makes ([`Presenter::hold`]).
    ///
    /// [`Presenter::hold`]: crate::Presenter::hold
    pub fn new(present: impl FnOnce() + Send + 'static) -> Self {
        Self {
            present: Box::new(present),
            pixel_size: (0, 0),
            sequence: 0,
        }
    }

    /// The size, in pixels, of the frame this image was drawn for.
    pub fn pixel_size(&self) -> (u32, u32) {
        self.pixel_size
    }

    /// The mailbox sequence of the frame this image was drawn for.
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub(crate) fn set_frame(&mut self, pixel_size: (u32, u32), sequence: u64) {
        self.pixel_size = pixel_size;
        self.sequence = sequence;
    }

    /// Gives the image to the window system, on the thread that calls this.
    pub fn present(self) {
        elg_core::elg_zone!("present a held image");

        (self.present)();
    }
}

/// What became of an image that was to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// It was given to the window system.
    Presented,
    /// It was not shown: the surface could not be had this time. The next image that is shown
    /// answers for it.
    Skipped,
}

/// The formats a surface is configured in, best first. The shaders write linear light and the
/// hardware encodes it, so a format that is not sRGB is drawn through an sRGB view.
const FORMATS: [wgpu::TextureFormat; 4] = [
    wgpu::TextureFormat::Bgra8UnormSrgb,
    wgpu::TextureFormat::Rgba8UnormSrgb,
    wgpu::TextureFormat::Bgra8Unorm,
    wgpu::TextureFormat::Rgba8Unorm,
];

/// The format to configure a surface in and the format to draw into it with, out of those it
/// supports.
fn choose_format(
    supported: &[wgpu::TextureFormat],
) -> Option<(wgpu::TextureFormat, wgpu::TextureFormat)> {
    FORMATS
        .into_iter()
        .find(|format| supported.contains(format))
        .map(|format| (format, format.add_srgb_suffix()))
}

/// How the surface of a window blends with what is behind it: not at all for a window that is not
/// see-through, and by its alpha, where the system can, for one that is.
fn choose_alpha(
    supported: &[wgpu::CompositeAlphaMode],
    transparent: bool,
) -> wgpu::CompositeAlphaMode {
    use wgpu::CompositeAlphaMode::*;

    let order = if transparent {
        [PreMultiplied, PostMultiplied, Opaque, Inherit]
    } else {
        [Opaque, Inherit, PreMultiplied, PostMultiplied]
    };

    order
        .into_iter()
        .find(|mode| supported.contains(mode))
        .unwrap_or(Auto)
}

/// What to do about a surface that did not give a texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// Configure it again and try once more: it is out of date or was not ready in time.
    Reconfigure,
    /// Make a new surface and try once more.
    NewSurface,
    /// Give up on this image.
    Skip,
}

fn fault_of(result: &wgpu::CurrentSurfaceTexture) -> Fault {
    use wgpu::CurrentSurfaceTexture::*;

    match result {
        Timeout | Outdated => Fault::Reconfigure,
        Lost => Fault::NewSurface,
        Occluded | Validation | Success(_) | Suboptimal(_) => Fault::Skip,
    }
}

struct Configured {
    size: (u32, u32),
    /// The device the surface was configured for.
    generation: u64,
    view_format: wgpu::TextureFormat,
}

/// Shows images in one window.
pub struct SurfacePresenter {
    window: RawWindow,
    /// Declared before `surface` so all swapchains are destroyed before the `VkSurfaceKHR`.
    custom: Option<Box<dyn CustomSwapchain>>,
    surface: wgpu::Surface<'static>,
    configured: Option<Configured>,
    /// Set when the surface reported that its configuration no longer fits.
    stale: bool,
    surfaces_made: u64,
    blit: Blit,
    /// Whether the window is see-through.
    transparent: bool,
    /// What the part of a surface image past the window's image is filled with (linear, premultiplied): the window's
    /// background.
    margin: [f32; 4],
    /// The size of the last image drawn into the surface. When the image is of another size, the margin moved, and
    /// the whole surface is said to have changed, not the damage of the image alone.
    drawn_size: Option<(u32, u32)>,
    /// The surface was configured since an image was last presented through it (`StepTarget::surface_presented`).
    configured_unshown: bool,
    /// The last [`hold`](Self::hold) acquired its image directly from `self.surface` rather than a [`StepTarget`].
    last_hold_used_surface: bool,
}

/// The steps, in pixels, that the swapchain of a window grows by where it may be larger than the window's image
/// (`SurfacePresenter::surface_size`).
const SURFACE_STEP: u32 = 256;

impl SurfacePresenter {
    /// A presenter for `window`. `surface` is the one `GpuContext::new_for_surface` made for it, if
    /// the context was made for this window; otherwise one is made here.
    pub fn new(
        context: &GpuContext,
        window: RawWindow,
        surface: Option<wgpu::Surface<'static>>,
    ) -> Result<Self, Error> {
        let surface = match surface {
            Some(surface) => surface,
            None => make_surface(context, &window)?,
        };

        let custom = window
            .swapchain
            .as_ref()
            .and_then(|make| make(context, &surface));

        if let Some(step) = &window.step {
            step.clone().prepare(context);
        }

        Ok(Self {
            window,
            custom,
            surface,
            configured: None,
            stale: false,
            surfaces_made: 1,
            blit: Blit::default(),
            transparent: false,
            margin: [0.0, 0.0, 0.0, 1.0],
            drawn_size: None,
            configured_unshown: false,
            last_hold_used_surface: false,
        })
    }

    /// Reuses compiled blit shader/pipelines shared across windows on the same device.
    pub fn share_blit(&mut self, blit: &SharedBlit) {
        self.blit.share_pipelines(blit);
    }

    /// Makes the surface blend with what is behind the window by the alpha of what is drawn, as a
    /// window that is see-through needs, where the system can.
    pub fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;

        self
    }

    /// Fills the part of a surface image past the window's image with `background`, the window's.
    pub fn set_margin(&mut self, background: elg_paint::Color) {
        self.margin = super::quads::clear_color(background);
    }

    /// The size the surface is made at for a window's image of `size`. A swapchain of DX12 shows an image that is
    /// larger than the window from its top left corner, not stretched (`DXGI_SCALING_NONE`, a change of
    /// `third_party/wgpu-hal`, built with the feature `patched-wgpu-hal`; the swapchain of wgpu-hal as published
    /// stretches it to the window, and there the surface is the image's size too), so there the surface is the next multiple of `SURFACE_STEP` in each direction: a window
    /// that is resized makes its swapchain again only when that changes (and DX12 waits for the GPU at each), and where
    /// a window grows faster than its frames, what shows past the image is the window's background, not black. Every
    /// other surface is the image's size: Vulkan's must be the window's, and Metal's layer shows what is not its size
    /// from the corner itself. A see-through window keeps its size, as its swapchain may be one for composition, which
    /// stretches.
    fn surface_size(&self, context: &GpuContext, size: (u32, u32)) -> (u32, u32) {
        let padded = cfg!(feature = "patched-wgpu-hal");

        if self.transparent || !padded || context.info().backend != wgpu::Backend::Dx12 {
            return size;
        }

        let largest = context.device.limits().max_texture_dimension_2d;
        let up = |side: u32| {
            side.div_ceil(SURFACE_STEP)
                .saturating_mul(SURFACE_STEP)
                .min(largest)
                .max(side)
        };

        (up(size.0), up(size.1))
    }

    /// The window's surface, for choosing a device that can present to it.
    pub fn surface(&self) -> &wgpu::Surface<'static> {
        &self.surface
    }

    /// How many surfaces have been made. A new one shows nothing of what the window showed, so the
    /// whole window must be drawn again when this changes.
    pub fn surfaces_made(&self) -> u64 {
        self.surfaces_made
    }

    /// Makes the surface fit `size` and the device, when it does not already.
    fn prepare(&mut self, context: &GpuContext, size: (u32, u32)) -> bool {
        if size.0 == 0 || size.1 == 0 {
            return false;
        }

        let fits = !self.stale
            && self
                .configured
                .as_ref()
                .is_some_and(|c| c.size == size && c.generation == context.generation());

        if fits {
            return true;
        }

        let capabilities = self.surface.get_capabilities(&context.adapter);

        let Some((format, view_format)) = choose_format(&capabilities.formats) else {
            log_error("the window's surface has no format to draw in");

            return false;
        };

        let view_formats = if view_format == format {
            Vec::new()
        } else {
            vec![view_format]
        };

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.0,
            height: size.1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: frame_latency(),
            alpha_mode: choose_alpha(&capabilities.alpha_modes, self.transparent),
            view_formats,
            // The backend's choice, which for these formats is sRGB.
            color_space: wgpu::SurfaceColorSpace::Auto,
        };

        self.surface.configure(&context.device, &config);
        self.stale = false;
        self.configured_unshown = true;
        self.last_hold_used_surface = false;
        // A surface configured anew holds nothing of what was drawn.
        self.drawn_size = None;
        self.configured = Some(Configured {
            size,
            generation: context.generation(),
            view_format,
        });

        true
    }

    /// Notes that an image returned by [`hold`](Self::hold) was dropped without being presented.
    /// On Vulkan `discard_texture` is a no-op, so keeping the swapchain would leak the acquired
    /// image; marking the surface stale forces a reconfigure before the next acquire.
    pub fn discarded_held(&mut self) {
        if std::mem::take(&mut self.last_hold_used_surface) {
            if let Some(custom) = &mut self.custom {
                custom.discarded_held();
            } else {
                self.stale = true;
            }
        }
    }

    /// Shows `image`, the window's whole image, in the window. `damage` is the part of it that
    /// changed since the last image shown, as a hint to the window system; empty for all of it.
    pub fn show(&mut self, context: &GpuContext, image: &Target, damage: &[PixelRect]) -> Shown {
        elg_core::elg_zone!("present");
        self.last_hold_used_surface = false;

        match self.draw_into_surface(context, image, damage) {
            Some(held) => {
                elg_core::elg_zone!("queue present");

                held.present();

                if let Some(step) = &self.window.step {
                    let configured = std::mem::take(&mut self.configured_unshown);

                    step.surface_presented(context, configured);
                }

                Shown::Presented
            }
            None => Shown::Skipped,
        }
    }

    /// Draws `image` into the window's next surface image as [`show`](Self::show) does, and gives it back without
    /// presenting it; none when the surface could not be had this time. Where the window has a [`StepTarget`], the
    /// image goes there, and not to the surface.
    pub fn hold(
        &mut self,
        context: &GpuContext,
        image: &Target,
        damage: &[PixelRect],
    ) -> Option<HeldImage> {
        elg_core::elg_zone!("hold an image");

        if let Some(step) = self.window.step.clone()
            && let Some(held) = self.draw_into_step(step, context, image)
        {
            self.last_hold_used_surface = false;

            return Some(held);
        }

        let held = self.draw_into_surface(context, image, damage);

        self.last_hold_used_surface = held.is_some();

        held
    }

    /// Draws `image` into the texture of `step`, and gives back what shows it; none where the step target cannot take
    /// it with this device.
    fn draw_into_step(
        &mut self,
        step: Arc<dyn StepTarget>,
        context: &GpuContext,
        image: &Target,
    ) -> Option<HeldImage> {
        let size = (image.width, image.height);
        let (texture, view_format) = step.texture(context, size)?;
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(view_format),
            ..Default::default()
        });

        {
            elg_core::elg_zone!("copy to the step target");

            self.blit
                .draw(context, &image.view, &view, view_format, size, self.margin);
        }

        step.hand_over(context, size)
    }

    fn draw_into_surface(
        &mut self,
        context: &GpuContext,
        image: &Target,
        damage: &[PixelRect],
    ) -> Option<HeldImage> {
        if self.custom.is_some() {
            return self.draw_into_custom(context, image, damage);
        }

        let size = self.surface_size(context, (image.width, image.height));

        let prepared = {
            elg_core::elg_zone!("swapchain configure");

            self.prepare(context, size)
        };

        if !prepared {
            return None;
        }

        // A second try, after what the first one's fault asked for.
        for attempt in 0..2 {
            let acquired = {
                elg_core::elg_zone!("acquire the next image");

                self.surface.get_current_texture()
            };

            match acquired {
                wgpu::CurrentSurfaceTexture::Success(texture) => {
                    return self.draw(context, texture, image, damage);
                }
                wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                    // Shown now, and configured again for the next.
                    self.stale = true;

                    return self.draw(context, texture, image, damage);
                }
                failed => {
                    let fault = fault_of(&failed);

                    if attempt == 1 || fault == Fault::Skip {
                        return None;
                    }

                    if fault == Fault::NewSurface && !self.replace_surface(context) {
                        return None;
                    }

                    self.stale = true;
                }
            }

            if !self.prepare(context, size) {
                return None;
            }
        }

        None
    }

    fn draw_into_custom(
        &mut self,
        context: &GpuContext,
        image: &Target,
        damage: &[PixelRect],
    ) -> Option<HeldImage> {
        for attempt in 0..2 {
            let custom = self.custom.as_mut()?;

            let outcome = custom.draw(
                context,
                &mut self.blit,
                CustomDrawArgs {
                    surface: &self.surface,
                    image,
                    damage,
                    margin: self.margin,
                    transparent: self.transparent,
                },
            );

            match outcome {
                CustomDraw::Ready(held) => return Some(held),
                CustomDraw::Skipped => return None,
                CustomDraw::SurfaceLost => {
                    if attempt == 1 || !self.replace_surface(context) {
                        return None;
                    }
                }
            }
        }

        None
    }

    fn replace_surface(&mut self, context: &GpuContext) -> bool {
        if let Some(mut custom) = self.custom.take() {
            custom.clear();
        }

        match make_surface(context, &self.window) {
            Ok(surface) => {
                self.surface = surface;
                self.custom = self
                    .window
                    .swapchain
                    .as_ref()
                    .and_then(|make| make(context, &self.surface));
                self.configured = None;
                self.drawn_size = None;
                self.surfaces_made += 1;

                true
            }
            Err(error) => {
                log_error(&format!("could not make a new surface: {error}"));

                false
            }
        }
    }

    /// Copies `image` into the surface image `texture`, which is then ready to be presented.
    fn draw(
        &mut self,
        context: &GpuContext,
        texture: wgpu::SurfaceTexture,
        image: &Target,
        damage: &[PixelRect],
    ) -> Option<HeldImage> {
        let view_format = self.configured.as_ref().map(|c| c.view_format)?;

        let view = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(view_format),
            ..Default::default()
        });

        {
            elg_core::elg_zone!("copy to the surface");

            self.blit.draw(
                context,
                &image.view,
                &view,
                view_format,
                (image.width, image.height),
                self.margin,
            );
        }

        let size = (image.width, image.height);
        let resized = self.drawn_size.replace(size) != Some(size);
        // No rectangle: all of it changed.
        let damage = if resized { &[][..] } else { damage };
        let rects: Vec<wgpu::Rect<u32>> = damage
            .iter()
            .filter_map(|rect| {
                let x0 = rect.x.max(0) as u64;
                let y0 = rect.y.max(0) as u64;
                let x1 = (i64::from(rect.x) + i64::from(rect.width))
                    .clamp(0, i64::from(image.width)) as u64;
                let y1 = (i64::from(rect.y) + i64::from(rect.height))
                    .clamp(0, i64::from(image.height)) as u64;
                (x1 > x0 && y1 > y0).then_some(wgpu::Rect {
                    x: x0 as u32,
                    y: y0 as u32,
                    w: (x1 - x0) as u32,
                    h: (y1 - y0) as u32,
                })
            })
            .collect();

        let queue = context.queue.clone();

        Some(HeldImage::new(move || {
            queue.present_with_damage(texture, &rects);
        }))
    }
}

impl Drop for SurfacePresenter {
    fn drop(&mut self) {
        // Detach platform visual / step resources BEFORE `self.custom` and `self.surface` drop so
        // DirectComposition releases its swapchain reference and any shared step textures enqueue
        // their GPU drops before `RemoveWindow` polls the device.
        if let Some(step) = &self.window.step {
            step.teardown();
        }
    }
}

fn make_surface(context: &GpuContext, window: &RawWindow) -> Result<wgpu::Surface<'static>, Error> {
    // SAFETY: `SurfacePresenter` is owned by the render thread, which drops it on `RemoveWindow`
    // and shutdown before the UI thread destroys the window (and leaks the window if shutdown
    // times out).
    unsafe { window.make_surface(&context.instance) }
        .map_err(|e| Error::gpu(format!("could not make a surface for the window: {e}")))
}

/// How many frames the window system may hold ahead of the one on the screen: 2, or what
/// `ELG_FRAME_LATENCY` says (1 to 3). Fewer is less time from drawing to showing, and less room for the
/// drawing and the showing to overlap.
fn frame_latency() -> u32 {
    static LATENCY: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

    *LATENCY.get_or_init(|| {
        std::env::var("ELG_FRAME_LATENCY")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .map_or(2, |frames| frames.clamp(1, 3))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::CompositeAlphaMode as Alpha;
    use wgpu::TextureFormat as Format;

    #[test]
    fn the_best_supported_format_is_chosen_and_drawn_into_through_an_srgb_view() {
        assert_eq!(
            choose_format(&[Format::Bgra8Unorm, Format::Bgra8UnormSrgb]),
            Some((Format::Bgra8UnormSrgb, Format::Bgra8UnormSrgb))
        );
        assert_eq!(
            choose_format(&[Format::Rgba8Unorm, Format::Rgba8UnormSrgb]),
            Some((Format::Rgba8UnormSrgb, Format::Rgba8UnormSrgb))
        );
        assert_eq!(
            choose_format(&[Format::Rgba8Unorm, Format::Bgra8Unorm]),
            Some((Format::Bgra8Unorm, Format::Bgra8UnormSrgb))
        );
        assert_eq!(choose_format(&[Format::Rgba16Float]), None);
    }

    #[test]
    fn a_see_through_window_prefers_the_modes_that_blend_by_alpha() {
        assert_eq!(
            choose_alpha(
                &[Alpha::Opaque, Alpha::PostMultiplied, Alpha::PreMultiplied],
                true
            ),
            Alpha::PreMultiplied
        );
        assert_eq!(
            choose_alpha(&[Alpha::Opaque, Alpha::PostMultiplied], true),
            Alpha::PostMultiplied
        );
        // With nothing to blend by it is drawn opaque.
        assert_eq!(choose_alpha(&[Alpha::Opaque], true), Alpha::Opaque);
    }

    #[test]
    fn an_opaque_window_prefers_opaque_then_inherit() {
        assert_eq!(
            choose_alpha(&[Alpha::PreMultiplied, Alpha::Opaque], false),
            Alpha::Opaque
        );
        assert_eq!(
            choose_alpha(&[Alpha::PostMultiplied, Alpha::Inherit], false),
            Alpha::Inherit
        );
        assert_eq!(
            choose_alpha(&[Alpha::PostMultiplied], false),
            Alpha::PostMultiplied
        );
        assert_eq!(choose_alpha(&[], false), Alpha::Auto);
    }

    #[test]
    fn a_timeout_or_outdated_surface_is_configured_again_and_a_lost_one_is_made_again() {
        use wgpu::CurrentSurfaceTexture as Result;

        assert_eq!(fault_of(&Result::Timeout), Fault::Reconfigure);
        assert_eq!(fault_of(&Result::Outdated), Fault::Reconfigure);
        assert_eq!(fault_of(&Result::Lost), Fault::NewSurface);
        assert_eq!(fault_of(&Result::Occluded), Fault::Skip);
        assert_eq!(fault_of(&Result::Validation), Fault::Skip);
    }
}
