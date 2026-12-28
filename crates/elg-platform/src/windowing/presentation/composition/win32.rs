//! The visual of DirectComposition that a window's images are shown in as a rule, and the swapchain of the copy model of
//! Direct3D 11 that its frames in step go to (see the module above).

use elg_render::gpu::{GpuContext, HeldImage, StepTarget, SurfaceSource};
use raw_window_handle::{
    HasWindowHandle, RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};
use std::num::NonZeroIsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HMODULE, HWND, LUID};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_QUERY_DESC, D3D11_QUERY_EVENT,
    D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11Device1, ID3D11DeviceContext,
    ID3D11Query, ID3D11Texture2D,
};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_FLAG_SHARED, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC,
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS, D3D12_RESOURCE_STATE_COMMON,
    D3D12_TEXTURE_LAYOUT_UNKNOWN, ID3D12Resource,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_UNSPECIFIED, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_MWA_NO_ALT_ENTER,
    DXGI_MWA_NO_WINDOW_CHANGES, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter,
    IDXGIDevice, IDXGIFactory2, IDXGIFactory4, IDXGISwapChain1,
};
use windows::core::{Interface, PCWSTR};

type Hal = wgpu::hal::api::Dx12;

/// The texture that frames in step are drawn into is made larger than the frame, in steps of this many pixels, so that
/// it is made again only when a window grows past a step.
const TEXTURE_STEP: u32 = 256;

/// How long the render thread waits for the GPU to finish a frame in step before it hands it over: the window's thread
/// copies it with another device, which does not wait for this one.
const DRAWN_TIMEOUT: Duration = Duration::from_millis(250);

/// The visual of a window and the way its frames in step go, for as long as the window is there.
pub(in crate::windowing) struct Composition {
    shared: Arc<Shared>,
}

impl Composition {
    /// Lays a visual over `window` that its images will be shown in. None where DirectComposition is not there.
    ///
    /// A see-through window (`see_through`, a popup) is shown in one too: a swapchain made for composition is the
    /// only one that Windows blends by its alpha, and one of the window shows what is clear as black. It has no
    /// surface of its own to copy frames into, so its frames are never copied (`takes_frames`, `copies_frames`).
    pub(in crate::windowing) fn new(
        window: &winit::window::Window,
        see_through: bool,
    ) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };

        match Visual::over(hwnd(handle.hwnd)) {
            Ok(visual) => Some(Self {
                shared: Arc::new(Shared {
                    window: handle.hwnd,
                    see_through,
                    composing: AtomicBool::new(false),
                    stepping: AtomicBool::new(false),
                    broken: AtomicBool::new(false),
                    state: Mutex::new(State {
                        visual,
                        copier: None,
                        texture: None,
                        copy_done: None,
                        swapchain: None,
                    }),
                }),
            }),
            Err(error) => {
                elg_core::log_warning(&format!(
                    "a window is drawn without DirectComposition, and its edges may lag while it is resized: {error}"
                ));

                None
            }
        }
    }

    /// How the render thread makes the window's surface: from the visual, where wgpu has Direct3D 12, and from the
    /// window elsewhere.
    pub(in crate::windowing) fn source(&self) -> SurfaceSource {
        let shared = self.shared.clone();

        Arc::new(move |instance: &wgpu::Instance| shared.make_surface(instance))
    }

    /// Where the window's frames in step go.
    pub(in crate::windowing) fn step(&self) -> Arc<dyn StepTarget> {
        self.shared.clone()
    }

    /// Whether the window's frames in step can go to the swapchain of the copy model: the surface was made from the
    /// visual, and nothing has failed.
    pub(in crate::windowing) fn takes_frames(&self) -> bool {
        self.shared.copies() && self.shared.composing.load(Ordering::Relaxed)
    }

    /// Whether a frame handed over can be copied into the window's own surface: nothing has failed. The surface may not
    /// be made yet; where it is not made from the visual (a backend other than DX12), what is handed over is an image of
    /// the swapchain of the window, presented as it would have been.
    pub(in crate::windowing) fn copies_frames(&self) -> bool {
        self.shared.copies()
    }

    /// Says whether Windows' modal loop of a move or a resize is running for the window: while it is, an image
    /// presented through wgpu (one that the render thread draws of its own, as the tiles of a scroll view drawn ahead)
    /// does not put the visual back.
    pub(in crate::windowing) fn set_stepping(&self, stepping: bool) {
        self.shared.stepping.store(stepping, Ordering::Relaxed);
    }
}

/// What the render thread and the thread of the window both reach.
struct Shared {
    window: NonZeroIsize,
    /// The window shows what is behind it, and has no surface of its own that frames are copied into.
    see_through: bool,
    /// The surface of the window was made from the visual.
    composing: AtomicBool,
    /// See `Composition::set_stepping`.
    stepping: AtomicBool,
    /// Something of the copy failed: frames in step go to the surface from now on, and it is said once.
    broken: AtomicBool,
    state: Mutex<State>,
}

// SAFETY: the objects of COM in it are used only with the lock held, one thread at a time; the swapchain of the window
// only by the thread of the window (`present`), which made it. Direct3D 11's device, DXGI's and DirectComposition's
// objects may be used from any thread that way.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

struct State {
    visual: Visual,
    /// The device of Direct3D 11 of the adapter of the renderer's device, and that device's generation: the app's one
    /// (`shared_copier`).
    copier: Option<Arc<Copier>>,
    texture: Option<Arc<SharedTexture>>,
    /// Event query used to wait for D3D11 to finish reading `texture` before D3D12 can overwrite it.
    copy_done: Option<ID3D11Query>,
    /// The swapchain of the copy model of the window, and the size of its buffer.
    swapchain: Option<(IDXGISwapChain1, (u32, u32))>,
}

impl Drop for State {
    fn drop(&mut self) {
        self.release_step_resources();
    }
}

/// Shared DirectComposition device reused across all windows of the process while any window is
/// alive, avoiding a fresh compositor device per popup or tool window.
struct DCompDevice(IDCompositionDevice);

// SAFETY: `IDCompositionDevice` is free-threaded on Windows.
unsafe impl Send for DCompDevice {}
// SAFETY: `IDCompositionDevice` is free-threaded on Windows.
unsafe impl Sync for DCompDevice {}

static SHARED_DCOMP: Mutex<Option<Weak<DCompDevice>>> = Mutex::new(None);

fn shared_dcomp() -> windows::core::Result<Arc<DCompDevice>> {
    let mut slot = SHARED_DCOMP.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = slot.as_ref().and_then(Weak::upgrade) {
        return Ok(existing);
    }

    // SAFETY: a device of DirectComposition with no device of DXGI, for content that swapchains give it.
    let device: IDCompositionDevice = unsafe { DCompositionCreateDevice(None)? };
    let shared = Arc::new(DCompDevice(device));
    *slot = Some(Arc::downgrade(&shared));
    Ok(shared)
}

/// The visual of a window, laid over its own surface while it is the root of the window's target.
struct Visual {
    device: Arc<DCompDevice>,
    target: IDCompositionTarget,
    visual: IDCompositionVisual,
    /// Whether it is the root of the target, and so shown.
    shown: bool,
    /// Set once `detach()` has cleared visual content and committed so `Drop` does not commit twice.
    detached: bool,
}

impl Visual {
    fn over(window: HWND) -> windows::core::Result<Self> {
        let device = shared_dcomp()?;
        // SAFETY: the window is a live one of this process; `topmost = false` places the visual
        // above the window's own redirection surface and below native child HWNDs (such as
        // embedded WebView2 hosts).
        let target = unsafe { device.0.CreateTargetForHwnd(window, false)? };
        // SAFETY: a new visual of the device.
        let visual = unsafe { device.0.CreateVisual()? };

        // SAFETY: the visual and the target are of the device.
        unsafe {
            target.SetRoot(&visual)?;
            device.0.Commit()?;
        }

        Ok(Self {
            device,
            target,
            visual,
            shown: true,
            detached: false,
        })
    }

    /// Shows the visual over the window's surface, or takes it away, from the next composition of the desktop.
    fn show(&mut self, shown: bool) -> windows::core::Result<()> {
        if self.shown == shown {
            return Ok(());
        }

        // SAFETY: the visual and the target are of the device.
        unsafe {
            if shown {
                self.target.SetRoot(&self.visual)?;
            } else {
                self.target.SetRoot(None)?;
            }

            self.device.0.Commit()?;
        }

        self.shown = shown;

        Ok(())
    }

    /// Detaches any DXGI swapchain bound to this visual and waits for DirectComposition to commit,
    /// so DWM drops its swapchain reference promptly on window teardown.
    fn detach(&mut self) {
        if self.detached {
            return;
        }

        self.detached = true;
        self.shown = false;

        // SAFETY: `self.visual`, `self.target`, and `self.device` belong together and are live.
        unsafe {
            let _ = self.visual.SetContent(None);
            let _ = self.target.SetRoot(None);
            let _ = self.device.0.Commit();
            let _ = self.device.0.WaitForCommitCompletion();
        }
    }
}

impl Drop for Visual {
    fn drop(&mut self) {
        self.detach();
    }
}

/// Direct3D 11's device of the adapter that wgpu draws with.
struct Copier {
    generation: u64,
    device: ID3D11Device,
    /// The immediate `ID3D11DeviceContext` is not thread-safe, so every use is serialized under
    /// this mutex (making `Sync` sound regardless of which thread calls `HeldImage::present`).
    context: Mutex<ID3D11DeviceContext>,
}

// SAFETY: `ID3D11Device` is free-threaded, and all uses of the immediate `ID3D11DeviceContext` are
// serialized by `self.context`.
unsafe impl Send for Copier {}
// SAFETY: as above.
unsafe impl Sync for Copier {}

/// The app's device of Direct3D 11 for copies, which its windows share while any window holds it:
/// making one takes long (tens of milliseconds, and more on some drivers), and holding a weak
/// reference lets it drop cleanly once the last window closes.
static SHARED_COPIER: Mutex<Option<Weak<Copier>>> = Mutex::new(None);

/// A texture of the renderer's device that Direct3D 11 opened too, which frames in step are drawn into.
struct SharedTexture {
    generation: u64,
    size: (u32, u32),
    texture: wgpu::Texture,
    opened: ID3D11Texture2D,
}

impl Shared {
    fn make_surface(
        &self,
        instance: &wgpu::Instance,
    ) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError> {
        // SAFETY: only whether the instance has Direct3D 12 is looked at.
        let direct3d12 = unsafe { instance.as_hal::<Hal>() }.is_some();

        if direct3d12 {
            let visual = self.lock().visual.visual.as_raw();
            // SAFETY: the visual is kept by `self` as long as the window, and the surface keeps it as well.
            let made = unsafe {
                instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CompositionVisual(visual))
            };

            if let Ok(surface) = made {
                self.composing.store(true, Ordering::Relaxed);

                return Ok(surface);
            }
        }

        self.composing.store(false, Ordering::Relaxed);

        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
            raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(self.window)),
        };

        // SAFETY: the window stays until every surface made from it has gone (`RawWindow::new`).
        unsafe { instance.create_surface_unsafe(target) }
    }

    /// Whether frames can be copied into the window's own surface: it has one, and nothing has failed.
    fn copies(&self) -> bool {
        !self.see_through && !self.broken.load(Ordering::Relaxed)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Says what failed once, and sends the frames in step to the surface from now on.
    fn fail(&self, what: &str, error: &windows::core::Error) {
        if !self.broken.swap(true, Ordering::Relaxed) {
            elg_core::log_warning(&format!(
                "a window's frames are shown without the copy that keeps them in step with its size, as {what} \
                 failed: {error}"
            ));
        }
    }

    /// Copies `size` of the captured `texture` into the window's swapchain and presents it, on the
    /// thread of the window, and takes the visual away so that the window's surface shows.
    fn present(&self, texture: &SharedTexture, size: (u32, u32)) {
        let mut state = self.lock();

        if let Err(error) = state.copy_and_present(hwnd(self.window), texture, size) {
            self.fail("presenting a frame", &error);
        }
    }
}

impl State {
    /// Drops transient per-window D3D11 copy-model resources (copy swapchain, shared texture, and
    /// completion query) and flushes the shared D3D11 immediate context so deferred destruction
    /// completes immediately rather than waiting for another window to use the copier.
    fn release_step_resources(&mut self) {
        let released = self.swapchain.take().is_some()
            | self.texture.take().is_some()
            | self.copy_done.take().is_some();

        if released && let Some(copier) = &self.copier {
            let d3d_ctx = copier
                .context
                .lock()
                .unwrap_or_else(PoisonError::into_inner);

            // SAFETY: serialized under `copier.context`; flushing processes deferred COM releases.
            unsafe {
                d3d_ctx.ClearState();
                d3d_ctx.Flush();
            }
        }
    }

    /// The device of Direct3D 11 for the renderer's device of `context`, made anew for a device of another generation.
    fn copier(&mut self, context: &GpuContext) -> windows::core::Result<&Copier> {
        let current = self
            .copier
            .as_ref()
            .is_some_and(|copier| copier.generation == context.generation());

        if !current {
            // What was of the device before goes with it.
            self.swapchain = None;
            self.texture = None;
            self.copy_done = None;
            self.copier = Some(shared_copier(luid_of(context)?, context.generation())?);
        }

        Ok(self.copier.as_ref().expect("made"))
    }

    /// A shared texture of at least `size` for the device of `context`.
    fn texture(
        &mut self,
        context: &GpuContext,
        size: (u32, u32),
    ) -> windows::core::Result<&Arc<SharedTexture>> {
        let generation = context.generation();
        let fits = self.texture.as_ref().is_some_and(|texture| {
            texture.generation == generation && texture.size.0 >= size.0 && texture.size.1 >= size.1
        });

        if !fits {
            let largest = context.device.limits().max_texture_dimension_2d;
            let up = |side: u32| {
                side.div_ceil(TEXTURE_STEP)
                    .saturating_mul(TEXTURE_STEP)
                    .min(largest)
                    .max(side)
            };
            let size = (up(size.0), up(size.1));
            let copier = self.copier(context)?;

            self.texture = Some(Arc::new(shared_texture(context, copier, size)?));
        }

        Ok(self.texture.as_ref().expect("made"))
    }

    fn copy_and_present(
        &mut self,
        window: HWND,
        texture: &SharedTexture,
        size: (u32, u32),
    ) -> windows::core::Result<()> {
        let Some(copier) = self.copier.as_ref() else {
            return Ok(());
        };

        if copier.generation != texture.generation
            || size.0 == 0
            || size.1 == 0
            || size.0 > texture.size.0
            || size.1 > texture.size.1
        {
            return Ok(());
        }

        if self.swapchain.is_none() {
            self.swapchain = Some((swapchain_for(&copier.device, window, size)?, size));
        }

        let (swapchain, buffer_size) = self.swapchain.as_mut().expect("made");

        if *buffer_size != size {
            // SAFETY: no buffer of the swapchain is held: each is let go of once it is copied into.
            unsafe {
                swapchain.ResizeBuffers(
                    0,
                    size.0,
                    size.1,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
            }

            *buffer_size = size;
        }

        if self.copy_done.is_none() {
            let desc = D3D11_QUERY_DESC {
                Query: D3D11_QUERY_EVENT,
                MiscFlags: 0,
            };
            let mut query = None;
            // SAFETY: valid query descriptor on this live D3D11 device.
            unsafe { copier.device.CreateQuery(&desc, Some(&mut query))? };
            self.copy_done = query;
        }

        // SAFETY: the buffer is of the swapchain of this device; the region is inside both textures (checked above),
        // and the GPU finished drawing the shared one before it was handed over.
        unsafe {
            let buffer: ID3D11Texture2D = swapchain.GetBuffer(0)?;
            let region = D3D11_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: size.0,
                bottom: size.1,
                back: 1,
            };

            let d3d_ctx = copier
                .context
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            d3d_ctx.CopySubresourceRegion(&buffer, 0, 0, 0, 0, &texture.opened, 0, Some(&region));
            // Wait for D3D11 to finish reading the shared texture before returning, so D3D12 on
            // the render thread cannot overwrite it while D3D11 is still sampling from it.
            if let Some(query) = &self.copy_done {
                d3d_ctx.End(query);
                d3d_ctx.Flush();
                let deadline = std::time::Instant::now() + DRAWN_TIMEOUT;
                let mut done: u32 = 0;
                while done == 0
                    && d3d_ctx
                        .GetData(
                            query,
                            Some(std::ptr::from_mut(&mut done).cast()),
                            std::mem::size_of::<u32>() as u32,
                            0,
                        )
                        .is_ok()
                {
                    if std::time::Instant::now() >= deadline {
                        break;
                    }
                    std::thread::yield_now();
                }
            }
        }

        // SAFETY: a swapchain of a window of the copy model, presented on the thread of the window, which made it.
        unsafe { swapchain.Present(0, DXGI_PRESENT(0)).ok()? };

        // After the image, so that the window's surface does not show without it.
        self.visual.show(false)
    }
}

impl StepTarget for Shared {
    fn texture(
        &self,
        context: &GpuContext,
        size: (u32, u32),
    ) -> Option<(wgpu::Texture, wgpu::TextureFormat)> {
        let usable = context.info().backend == wgpu::Backend::Dx12
            && self.composing.load(Ordering::Relaxed)
            && self.copies();

        if !usable || size.0 == 0 || size.1 == 0 {
            return None;
        }

        let mut state = self.lock();

        match state.texture(context, size) {
            Ok(texture) => Some((texture.texture.clone(), wgpu::TextureFormat::Bgra8UnormSrgb)),
            Err(error) => {
                drop(state);
                self.fail("sharing a texture with Direct3D 11", &error);

                None
            }
        }
    }

    fn prepare(self: Arc<Self>, context: &GpuContext) {
        if self.broken.load(Ordering::Relaxed) {
            return;
        }

        let generation = context.generation();

        // Fast path: reuse an already-live D3D11 copier from another window without spawning a
        // background thread.
        if let Some(copier) = existing_copier(generation) {
            let mut state = self.lock();
            if state.copier.is_none() {
                state.copier = Some(copier);
            }
            return;
        }

        // The device for copies is made while the first frame is laid out and drawn, and stored on
        // `self.state.copier` so the strong reference stays alive until the first hand-over uses it.
        let Ok(luid) = luid_of(context) else {
            return;
        };
        let weak = Arc::downgrade(&self);

        let _ = std::thread::Builder::new()
            .name("Elegance copier".into())
            .spawn(move || {
                if let Ok(copier) = shared_copier(luid, generation)
                    && let Some(shared) = weak.upgrade()
                {
                    let mut state = shared.lock();
                    if state.copier.is_none() {
                        state.copier = Some(copier);
                    }
                }
            });
    }

    fn hand_over(self: Arc<Self>, context: &GpuContext, size: (u32, u32)) -> Option<HeldImage> {
        let shared_tex = self.lock().texture.as_ref()?.clone();
        let texture = shared_tex.texture.clone();
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame in step"),
            });

        // Direct3D 11 reads the texture in the common state, which wgpu calls the present one.
        encoder.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::TextureTransition {
                texture: &texture,
                selector: None,
                state: wgpu::TextureUses::PRESENT,
            }),
        );

        let submitted = context.queue.submit([encoder.finish()]);
        let _waiting =
            elg_core::profile::Zone::new("wait for the GPU before a frame is handed over");
        let drawn = context.device.poll(wgpu::PollType::Wait {
            submission_index: submitted,
            timeout: Some(DRAWN_TIMEOUT),
        });

        if drawn.is_err() {
            return None;
        }

        Some(HeldImage::new(move || self.present(&shared_tex, size)))
    }

    fn surface_presented(&self, context: &GpuContext, configured: bool) {
        let put_back = {
            let state = self.lock();
            !state.visual.shown && !self.stepping.load(Ordering::Relaxed)
        };

        if put_back {
            // Poll the GPU without holding `self.state` so the UI thread never stalls if a new
            // resize starts while waiting for presentation.
            let _ = context.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(DRAWN_TIMEOUT),
            });

            let mut state = self.lock();
            if !state.visual.shown && !self.stepping.load(Ordering::Relaxed) {
                match state.visual.show(true) {
                    Ok(()) => {
                        // Wait until DWM has switched back to the DirectComposition visual before
                        // releasing the transient D3D11 copy swapchain and shared texture so steady-
                        // state windows do not retain extra framebuffer copies while idle.
                        // SAFETY: `state.visual.device` is live and `show(true)` just committed.
                        unsafe {
                            let _ = state.visual.device.0.WaitForCommitCompletion();
                        }
                        state.release_step_resources();
                    }
                    Err(error) => {
                        drop(state);
                        self.fail("putting the visual back", &error);
                    }
                }
            }
        } else if configured {
            let state = self.lock();
            // A new swapchain of wgpu was given to the visual, which shows once that is committed.
            // SAFETY: the device is the visual's.
            if let Err(error) = unsafe { state.visual.device.0.Commit() } {
                drop(state);
                self.fail("committing the visual", &error);
            }
        }
    }

    fn teardown(&self) {
        let mut state = self.lock();

        state.visual.detach();
        state.release_step_resources();
    }
}

fn hwnd(window: NonZeroIsize) -> HWND {
    HWND(window.get() as *mut std::ffi::c_void)
}

/// The identifier of the adapter of the renderer's device.
fn luid_of(context: &GpuContext) -> windows::core::Result<LUID> {
    // SAFETY: the device is only read, while the guard is held.
    let hal = unsafe { context.device.as_hal::<Hal>() }
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;

    // SAFETY: a live device.
    Ok(unsafe { hal.raw_device().GetAdapterLuid() })
}

/// Returns the shared Direct3D 11 copier if one is already alive for `generation`.
fn existing_copier(generation: u64) -> Option<Arc<Copier>> {
    let shared = SHARED_COPIER.lock().unwrap_or_else(PoisonError::into_inner);

    shared
        .as_ref()
        .and_then(Weak::upgrade)
        .filter(|copier| copier.generation == generation)
}

/// The app's device of Direct3D 11 for the adapter `luid` of the renderer's device of `generation`: the one made
/// before, or a new one for a device of another generation. A thread that asks while another makes it waits for it.
fn shared_copier(luid: LUID, generation: u64) -> windows::core::Result<Arc<Copier>> {
    let mut shared = SHARED_COPIER.lock().unwrap_or_else(PoisonError::into_inner);

    if let Some(copier) = shared
        .as_ref()
        .and_then(Weak::upgrade)
        .filter(|copier| copier.generation == generation)
    {
        return Ok(copier);
    }

    let made = Arc::new(make_copier(luid, generation)?);

    *shared = Some(Arc::downgrade(&made));

    Ok(made)
}

/// Direct3D 11's device of the adapter `luid`.
fn make_copier(luid: LUID, generation: u64) -> windows::core::Result<Copier> {
    elg_core::elg_zone!("make the device of Direct3D 11 that copies frames");

    // SAFETY: a factory of DXGI, and the adapter it has of the identifier of the device's.
    let adapter: IDXGIAdapter = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;

        factory.EnumAdapterByLuid(luid)?
    };

    let mut device = None;
    let mut device_context = None;

    // SAFETY: a device of the adapter, with the outputs asked for.
    unsafe {
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut device_context),
        )?;
    }

    let failed = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);

    Ok(Copier {
        generation,
        device: device.ok_or_else(failed)?,
        context: Mutex::new(device_context.ok_or_else(failed)?),
    })
}

/// A texture of `size` that the renderer's device draws into and Direct3D 11 copies from: BGRA, which the swapchain is,
/// with no type so that it is drawn through a view of sRGB.
fn shared_texture(
    context: &GpuContext,
    copier: &Copier,
    size: (u32, u32),
) -> windows::core::Result<SharedTexture> {
    let resource = {
        // SAFETY: the device is only read, while the guard is held.
        let hal = unsafe { context.device.as_hal::<Hal>() }
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: u64::from(size.0),
            Height: size.1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_B8G8R8A8_TYPELESS,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            // Simultaneous access: it is in the common state when the work of the queue is over, which is the state
            // another device reads it in.
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        };
        let mut resource: Option<ID3D12Resource> = None;

        // SAFETY: the descriptions are whole, and the resource comes back in `resource`.
        unsafe {
            hal.raw_device().CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_SHARED,
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut resource,
            )?;
        }

        resource.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?
    };

    let opened = open_in(copier, context, &resource)?;
    let texture = wrap(context, resource, size);

    Ok(SharedTexture {
        generation: context.generation(),
        size,
        texture,
        opened,
    })
}

/// The resource as Direct3D 11 sees it, through a handle that is closed once it is opened.
fn open_in(
    copier: &Copier,
    context: &GpuContext,
    resource: &ID3D12Resource,
) -> windows::core::Result<ID3D11Texture2D> {
    // SAFETY: the device is only read, while the guard is held.
    let hal = unsafe { context.device.as_hal::<Hal>() }
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    // SAFETY: the resource was made shared, by this device.
    let handle = unsafe {
        hal.raw_device()
            .CreateSharedHandle(resource, None, GENERIC_ALL.0, PCWSTR::null())?
    };
    let device: ID3D11Device1 = copier.device.cast()?;
    // SAFETY: the handle is the one just made, of a texture of the same adapter.
    let opened = unsafe { device.OpenSharedResource1(handle) };

    // SAFETY: the handle is ours, and opening the resource made a reference of its own.
    unsafe {
        let _ = CloseHandle(handle);
    }

    opened
}

/// The resource as a texture of wgpu, drawn into through a view of sRGB.
fn wrap(context: &GpuContext, resource: ID3D12Resource, size: (u32, u32)) -> wgpu::Texture {
    let extent = wgpu::Extent3d {
        width: size.0,
        height: size.1,
        depth_or_array_layers: 1,
    };
    let desc = wgpu::TextureDescriptor {
        label: Some("frames in step"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[wgpu::TextureFormat::Bgra8UnormSrgb],
        texture_binding_view_dimension: None,
    };

    // SAFETY: the resource is a 2D texture of one level and one sample, of the size, made with no type for the views
    // of both formats.
    let hal_texture = unsafe {
        wgpu::hal::dx12::Device::texture_from_raw(
            resource,
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureDimension::D2,
            extent,
            1,
            1,
            None,
        )
    };

    // SAFETY: the texture is of this device and was made as `desc` says, in the common state (which wgpu calls the
    // present one), with nothing in it yet.
    unsafe {
        context.device.create_texture_from_hal::<Hal>(
            hal_texture,
            &desc,
            wgpu::TextureUses::PRESENT,
            false,
        )
    }
}

/// A swapchain of the copy model for `window`, of `size`, of Direct3D 11's device: its image is copied into the
/// window's own surface, which the window manager shows with the size of the window.
fn swapchain_for(
    device: &ID3D11Device,
    window: HWND,
    size: (u32, u32),
) -> windows::core::Result<IDXGISwapChain1> {
    elg_core::elg_zone!("make the swapchain that frames are copied to");

    // SAFETY: the factory is the one of the device's adapter, as a swapchain of the device needs.
    let factory: IDXGIFactory2 = unsafe {
        let dxgi: IDXGIDevice = device.cast()?;

        dxgi.GetAdapter()?.GetParent()?
    };
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: size.0,
        Height: size.1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 1,
        // The buffer is always made the size of the window first.
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
        AlphaMode: DXGI_ALPHA_MODE_UNSPECIFIED,
        Flags: 0,
    };

    // SAFETY: the window is a live one of this process, with no other swapchain (wgpu's is the visual's), and the
    // description is whole. DXGI is kept from the window's messages, which are winit's.
    unsafe {
        let swapchain = factory.CreateSwapChainForHwnd(device, window, &desc, None, None)?;

        factory
            .MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES)?;

        Ok(swapchain)
    }
}
