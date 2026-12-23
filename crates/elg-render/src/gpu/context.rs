//! The wgpu instance, adapter, device and queue, and what the renderer needs to know about them.

use crate::gpu::{CacheIdentity, PipelineCacheSettings, PipelineCacheStore};
use elg_core::{Error, log_error};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Whether the adapter is a real GPU or a CPU rasterizer such as llvmpipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    Gpu,
    Cpu,
}

/// Which effects to draw: everything, or the cheaper subset meant for CPU adapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffectsSetting {
    /// Full effects on a GPU, fewer on a CPU adapter.
    #[default]
    Auto,
    /// Always full effects.
    Full,
    /// Always the cheaper subset.
    Fewer,
}

/// How much the renderer draws, after resolving [`EffectsSetting`] against the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effects {
    /// Backdrop blurs, view blurs, all shadows and multisampled paths.
    Full,
    /// Flat backdrops, no view blur, shadows for simple shapes only, unsampled paths.
    Fewer,
}

/// Choices for creating a [`GpuContext`].
#[derive(Debug, Clone, Copy, Default)]
pub struct GpuOptions {
    /// Ask for a software adapter. Tests use it for repeatable output.
    pub prefer_software: bool,
    /// Which effects to draw.
    pub effects: EffectsSetting,
}

impl GpuOptions {
    /// Options from `ELG_GPU_SOFTWARE` (`1` to prefer a software adapter) and `ELG_GPU_EFFECTS`
    /// (`auto`, `full` or `fewer`).
    pub fn from_env() -> Self {
        let effects = match std::env::var("ELG_GPU_EFFECTS").as_deref() {
            Ok("full") => EffectsSetting::Full,
            Ok("fewer") => EffectsSetting::Fewer,
            _ => EffectsSetting::Auto,
        };
        Self {
            prefer_software: std::env::var("ELG_GPU_SOFTWARE").is_ok_and(|v| v == "1"),
            effects,
        }
    }
}

/// What is called when the device is lost.
struct LossWaker(Arc<dyn Fn() + Send + Sync>);

impl std::fmt::Debug for LossWaker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LossWaker")
    }
}

/// What went wrong on the device, since it was created.
#[derive(Debug, Default)]
pub struct ErrorLog {
    count: AtomicUsize,
    first: Mutex<Option<String>>,
    lost: AtomicBool,
    loss_waker: Mutex<Option<LossWaker>>,
}

impl ErrorLog {
    fn record(&self, message: String) {
        log_error(&format!("GPU error: {message}"));
        self.count.fetch_add(1, Ordering::Relaxed);
        self.first
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert(message);
    }

    /// How many validation or out-of-memory errors the device reported. Tests expect zero.
    pub fn count(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }

    /// The first error's message, if any.
    pub fn first(&self) -> Option<String> {
        self.first.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether the device was lost and must be replaced.
    pub fn device_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Notes that the device was lost, and tells whoever asked to be told.
    fn mark_lost(&self) {
        self.lost.store(true, Ordering::Relaxed);

        let waker = self
            .loss_waker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|waker| waker.0.clone());

        if let Some(waker) = waker {
            waker();
        }
    }
}

/// A device and queue, with the facts about its adapter.
pub struct GpuContext {
    /// The instance, kept for creating surfaces.
    pub instance: wgpu::Instance,
    /// The adapter the device came from.
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Serializes `queue.submit` with raw Vulkan queue operations such as `vkQueuePresentKHR` and
    /// external semaphore waits. Replaced when the device is recovered.
    queue_lock: Arc<Mutex<()>>,
    info: wgpu::AdapterInfo,
    options: GpuOptions,
    effects: Effects,
    errors: Arc<ErrorLog>,
    generation: u64,
    pipelines: PipelineCaching,
}

/// The pipeline cache of a device, when one is asked for and the device can have one: wgpu's (Vulkan), or
/// where wgpu keeps none, the compiled shaders that the backend of the platform keeps (DX12).
struct PipelineCaching {
    store: Option<PipelineCacheStore>,
    cache: Option<wgpu::PipelineCache>,
    shaders: Option<Arc<dyn super::external::ExternalBackend>>,
    /// Set when a pipeline was made since the cache was last saved.
    dirty: AtomicBool,
    /// Set once a failure to save has been logged, so a run logs only the first.
    failure_logged: AtomicBool,
    /// How many bytes were read from disk when the cache was made.
    loaded_bytes: usize,
}

impl PipelineCaching {
    fn none() -> Self {
        Self {
            store: None,
            cache: None,
            shaders: None,
            dirty: AtomicBool::new(false),
            failure_logged: AtomicBool::new(false),
            loaded_bytes: 0,
        }
    }
}

/// Picks the adapter the options ask for, one that can present to `surface` when there is one.
fn pick_adapter(
    instance: &wgpu::Instance,
    options: GpuOptions,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, Error> {
    pollster::block_on(pick_adapter_async(instance, options, surface, false))
}

/// [`pick_adapter`] for a thread that cannot wait: in a browser the adapter is a promise that the page
/// keeps only while its one thread is free to run it.
/// The instance. On a page it is one that has the browser's WebGPU when it gives adapters, and WebGL
/// when it does not (a canvas gets one kind of context, so this is decided before it has either).
#[cfg(target_arch = "wasm32")]
async fn new_instance(_prefer_software: bool) -> wgpu::Instance {
    wgpu::util::new_instance_with_webgpu_detection(
        wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
    )
    .await
}

#[cfg(not(target_arch = "wasm32"))]
fn native_backend() -> wgpu::Backends {
    match elg_core::Os::current() {
        elg_core::Os::Windows => wgpu::Backends::DX12,
        elg_core::Os::MacOs => wgpu::Backends::METAL,
        elg_core::Os::Linux => wgpu::Backends::VULKAN,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn instance_descriptor(backends: Option<wgpu::Backends>) -> wgpu::InstanceDescriptor {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();

    // Creating an instance with `Backends::all()` loads every installed GPU driver stack (Vulkan,
    // OpenGL, DX12) into the process even though only one API is used. Prefer the OS native API
    // unless `WGPU_BACKEND` was explicitly requested.
    if std::env::var_os("WGPU_BACKEND").is_none()
        && let Some(backends) = backends
    {
        desc.backends = backends;
    }

    // Prefer the built-in Windows FXC compiler (`d3dcompiler_47.dll`) to avoid loading an external
    // `dxcompiler.dll` (~20 MB) from PATH unless DXC was compiled in or explicitly requested via
    // `WGPU_DX12_COMPILER`.
    #[cfg(not(feature = "dxc"))]
    if std::env::var_os("WGPU_DX12_COMPILER").is_none() {
        desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    }

    desc
}

#[cfg(not(target_arch = "wasm32"))]
fn new_native_instance(prefer_software: bool) -> (wgpu::Instance, bool) {
    if !prefer_software && std::env::var_os("WGPU_BACKEND").is_none() {
        // Prefer the OS native API without calling `enumerate_adapters` upfront: enumerating
        // probes every installed adapter (including WARP on Windows) and adds ~300 ms per call.
        return (
            wgpu::Instance::new(instance_descriptor(Some(native_backend()))),
            true,
        );
    }

    (wgpu::Instance::new(instance_descriptor(None)), false)
}

async fn pick_adapter_async(
    instance: &wgpu::Instance,
    options: GpuOptions,
    surface: Option<&wgpu::Surface<'_>>,
    native_only: bool,
) -> Result<wgpu::Adapter, Error> {
    let presents =
        |adapter: &wgpu::Adapter| surface.is_none_or(|s| adapter.is_surface_supported(s));

    // A software adapter is asked for by type: the fallback flag alone does not reliably pick one.
    if options.prefer_software {
        let found = instance
            .enumerate_adapters(wgpu::Backends::all())
            .await
            .into_iter()
            .find(|adapter| {
                adapter.get_info().device_type == wgpu::DeviceType::Cpu && presents(adapter)
            });

        if let Some(adapter) = found {
            return Ok(adapter);
        }
    }

    // When the instance already targets only the OS native backend (DX12 / Metal / Vulkan),
    // `request_adapter` directly selects the high-performance GPU without enumerating and opening
    // every secondary / software adapter (~300 ms faster on Windows DX12).
    if native_only {
        let request = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            force_fallback_adapter: false,
            ..Default::default()
        };
        if let Ok(adapter) = instance.request_adapter(&request).await {
            return Ok(adapter);
        }
        let fallback = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            force_fallback_adapter: true,
            ..Default::default()
        };
        if let Ok(adapter) = instance.request_adapter(&fallback).await {
            return Ok(adapter);
        }
    }

    if let Some(adapter) = best_adapter(instance, surface).await {
        return Ok(adapter);
    }

    let request = wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: surface,
        ..Default::default()
    };

    instance
        .request_adapter(&request)
        .await
        .map_err(|e| Error::gpu(format!("no graphics adapter: {e}")))
}

/// The adapter that the renderer draws with, of those of `instance` that are not the processor and can present to
/// `surface` if there is one: the best by `adapter_rank`. An app that draws with a device of its own on the GPU that
/// the renderer does, to share memory with it, asks for its adapter here. None where the instance has none of a
/// system's graphics APIs (a page, whose browser gives the one adapter it has to a request, to which a listing would
/// make another, without the preference for performance) or no such adapter.
pub async fn best_adapter(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Option<wgpu::Adapter> {
    let system_apis = wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::DX12;

    if !wgpu::Instance::enabled_backend_features().intersects(system_apis) {
        return None;
    }

    instance
        .enumerate_adapters(wgpu::Backends::all())
        .await
        .into_iter()
        .filter(|adapter| {
            surface.is_none_or(|s| adapter.is_surface_supported(s))
                && adapter.get_info().device_type != wgpu::DeviceType::Cpu
        })
        .min_by_key(|adapter| {
            let info = adapter.get_info();

            adapter_rank(info.device_type, info.backend)
        })
}

/// How an adapter ranks, lowest first: a GPU of its own before one that shares the processor's memory, and of the
/// same GPU, the graphics API of the system before the one that every system has. wgpu would try Vulkan first, and a
/// Windows machine whose driver has Vulkan drew with it: its swapchain shows black where an image is not the window's
/// size, and the interop of GPU images is DX12's there. `WGPU_BACKEND` still chooses an API.
fn adapter_rank(device_type: wgpu::DeviceType, backend: wgpu::Backend) -> (u8, u8) {
    let device = match device_type {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Other => 3,
        wgpu::DeviceType::Cpu => 4,
    };
    let api = match backend {
        wgpu::Backend::Metal | wgpu::Backend::Dx12 | wgpu::Backend::BrowserWebGpu => 0,
        wgpu::Backend::Vulkan => 1,
        wgpu::Backend::Gl => 2,
        wgpu::Backend::Noop => 3,
    };

    (device, api)
}

/// Opens a device on `adapter` whose errors and loss are recorded in `errors`.
fn open_device(
    adapter: &wgpu::Adapter,
    errors: &Arc<ErrorLog>,
) -> Result<(wgpu::Device, wgpu::Queue), Error> {
    pollster::block_on(open_device_async(adapter, errors))
}

/// [`open_device`] for a thread that cannot wait.
async fn open_device_async(
    adapter: &wgpu::Adapter,
    errors: &Arc<ErrorLog>,
) -> Result<(wgpu::Device, wgpu::Queue), Error> {
    // Pipeline caches are optional, and so are timestamps (the GPU time of a frame, for the overlay): asked for when
    // the adapter has them.
    let wanted = wgpu::Features::PIPELINE_CACHE | wgpu::Features::TIMESTAMP_QUERY;

    // What WebGPU promises, held down to what the adapter can do: WebGL has no compute shaders and
    // smaller limits, and asking for more than an adapter has is an error.
    let mut required_limits = wgpu::Limits::default().or_worse_values_from(&adapter.limits());
    // DX12 preallocates a shader-visible + CPU CBV/SRV/UAV descriptor heap sized to
    // `max_non_sampler_bindings` (~61 MiB for the default 1,000,000). Cap it to 32,768 (~2 MiB)
    // which is far above what UI scenes hold simultaneously while saving ~59 MiB per device.
    required_limits.max_non_sampler_bindings = required_limits.max_non_sampler_bindings.min(32_768);

    let descriptor = wgpu::DeviceDescriptor {
        label: Some("elegance"),
        required_features: adapter.features() & wanted,
        required_limits,
        // Favor smaller GPU suballocator blocks (8 MiB device / 4 MiB host instead of 128 / 64 MiB)
        // so UI windows do not commit hundreds of megabytes of unused driver heaps.
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    };

    let _zone = elg_core::profile::Zone::new("make the GPU device");

    // The backend of the platform may open the device, to enable what it imports frames with.
    let (device, queue) = match super::external::open_device(adapter, &descriptor) {
        Some(opened) => opened,
        None => adapter
            .request_device(&descriptor)
            .await
            .map_err(|e| Error::gpu(format!("could not create a graphics device: {e}")))?,
    };

    let sink = errors.clone();

    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        sink.record(error.to_string())
    }));

    let lost = errors.clone();

    device.set_device_lost_callback(move |reason, message| {
        // Destroying a device on purpose is not a loss.
        if reason != wgpu::DeviceLostReason::Destroyed {
            log_error(&format!("GPU device lost ({reason:?}): {message}"));
            lost.mark_lost();
        }
    });

    super::external::device_made(adapter, &device);

    Ok((device, queue))
}

fn kind_of(info: &wgpu::AdapterInfo) -> AdapterKind {
    if info.device_type == wgpu::DeviceType::Cpu {
        AdapterKind::Cpu
    } else {
        AdapterKind::Gpu
    }
}

/// Whether an adapter can draw the full effects: the blurs are drawn into `Rgba16Float` and
/// `R16Float` (blended, as a layer is), and the masks of paths into `R8Unorm` with four samples. A
/// phone in a browser, on WebGL, often cannot render to float textures; without them the cheaper
/// effects, which draw none of these, are what it gets.
fn can_draw_full_effects(
    features: impl Fn(wgpu::TextureFormat) -> wgpu::TextureFormatFeatures,
) -> bool {
    use wgpu::TextureFormatFeatureFlags as Flags;
    use wgpu::TextureUsages as Usages;

    let renders = |format: wgpu::TextureFormat| {
        let features = features(format);

        features.allowed_usages.contains(Usages::RENDER_ATTACHMENT)
            && features.flags.contains(Flags::BLENDABLE)
            && features.flags.contains(Flags::FILTERABLE)
    };
    let mask = features(super::MASK_FORMAT);

    renders(wgpu::TextureFormat::Rgba16Float)
        && renders(wgpu::TextureFormat::R16Float)
        && mask.allowed_usages.contains(Usages::RENDER_ATTACHMENT)
        && mask.flags.sample_count_supported(super::MASK_SAMPLES)
}

/// The effects to draw, and whether to say that the adapter cannot do the full ones: what the
/// setting says, and for `Auto` what the adapter can do (a CPU one, or one that cannot draw into float
/// textures, gets the cheaper ones). `Full` is always full: where the adapter cannot do it, that is
/// said and the failures are for the caller to see.
fn choose_effects(
    setting: EffectsSetting,
    kind: AdapterKind,
    can_draw_full: bool,
) -> (Effects, bool) {
    let resolved = match (setting, kind) {
        (EffectsSetting::Full, _) | (EffectsSetting::Auto, AdapterKind::Gpu) => Effects::Full,
        (EffectsSetting::Fewer, _) | (EffectsSetting::Auto, AdapterKind::Cpu) => Effects::Fewer,
    };

    if resolved == Effects::Full && !can_draw_full {
        return match setting {
            EffectsSetting::Auto => (Effects::Fewer, true),
            _ => (Effects::Full, true),
        };
    }

    (resolved, false)
}

fn resolve_effects(setting: EffectsSetting, adapter: &wgpu::Adapter) -> Effects {
    let can_draw_full = can_draw_full_effects(|f| adapter.get_texture_format_features(f));
    let (effects, say) = choose_effects(setting, kind_of(&adapter.get_info()), can_draw_full);

    if say {
        elg_core::log_warning(match effects {
            Effects::Fewer => {
                "the adapter cannot draw into float textures: blurs and shadows are left out"
            }
            Effects::Full => {
                "full effects were asked for, but the adapter cannot draw into float textures"
            }
        });
    }

    effects
}

impl GpuContext {
    /// Creates a device. Errors the device reports later are logged and counted in
    /// [`errors`](Self::errors), never fatal.
    pub fn new(options: GpuOptions) -> Result<Self, Error> {
        Self::new_for_surface(options, |_| None).map(|(context, _)| context)
    }

    /// Like [`new`](Self::new), on an adapter that can present to the surface that `make_surface`
    /// makes from the context's instance. A surface must come from the instance its adapter does,
    /// so it is made here and handed back. When `make_surface` gives none, any adapter will do.
    pub fn new_for_surface(
        options: GpuOptions,
        make_surface: impl FnMut(&wgpu::Instance) -> Option<wgpu::Surface<'static>>,
    ) -> Result<(Self, Option<wgpu::Surface<'static>>), Error> {
        pollster::block_on(Self::new_for_surface_async(options, make_surface))
    }

    /// [`new`](Self::new) for a thread that cannot wait, which is the one thread of a page: the
    /// adapter and the device are awaited, and the page's event loop runs them meanwhile.
    pub async fn new_async(options: GpuOptions) -> Result<Self, Error> {
        Self::new_for_surface_async(options, |_| None)
            .await
            .map(|(context, _)| context)
    }

    /// [`new_for_surface`](Self::new_for_surface) for a thread that cannot wait.
    pub async fn new_for_surface_async(
        options: GpuOptions,
        mut make_surface: impl FnMut(&wgpu::Instance) -> Option<wgpu::Surface<'static>>,
    ) -> Result<(Self, Option<wgpu::Surface<'static>>), Error> {
        #[cfg(target_arch = "wasm32")]
        let (instance, native_only) = (
            {
                let _zone = elg_core::profile::Zone::new("make the GPU instance");
                new_instance(options.prefer_software).await
            },
            false,
        );

        #[cfg(not(target_arch = "wasm32"))]
        let (mut instance, native_only) = {
            let _zone = elg_core::profile::Zone::new("make the GPU instance");
            new_native_instance(options.prefer_software)
        };

        #[cfg(target_arch = "wasm32")]
        let surface = make_surface(&instance);
        #[cfg(not(target_arch = "wasm32"))]
        let mut surface = make_surface(&instance);
        let adapter = {
            let _zone = elg_core::profile::Zone::new("pick the GPU adapter");

            match pick_adapter_async(&instance, options, surface.as_ref(), native_only).await {
                Ok(adapter) => adapter,
                #[cfg(not(target_arch = "wasm32"))]
                Err(_) if native_only => {
                    // Fall back to all enabled backends when the native API has no adapter (e.g.
                    // a Linux environment without Vulkan that only has GL).
                    drop(surface);
                    instance = wgpu::Instance::new(instance_descriptor(None));
                    surface = make_surface(&instance);
                    pick_adapter_async(&instance, options, surface.as_ref(), false).await?
                }
                Err(error) => return Err(error),
            }
        };
        let info = adapter.get_info();

        let errors = Arc::new(ErrorLog::default());
        let (device, queue) = open_device_async(&adapter, &errors).await?;

        let effects = resolve_effects(options.effects, &adapter);

        let context = Self {
            instance,
            adapter,
            device,
            queue,
            queue_lock: Arc::new(Mutex::new(())),
            info,
            options,
            effects,
            errors,
            generation: 0,
            pipelines: PipelineCaching::none(),
        };

        Ok((context, surface))
    }

    /// Replaces a lost device with a new one, on the same adapter when it still works and on a
    /// fresh choice of adapter when not. Returns whether a new device was made; `Ok(false)` when
    /// the device was not lost. Everything made on the old device is useless afterwards, which
    /// [`generation`](Self::generation) tells renderers. Fails only when no device can be made.
    pub fn recover(&mut self) -> Result<bool, Error> {
        self.recover_for(None)
    }

    /// Like [`recover`](Self::recover); a fresh choice of adapter is one that can present to
    /// `surface`, when there is one.
    pub fn recover_for(&mut self, surface: Option<&wgpu::Surface<'_>>) -> Result<bool, Error> {
        if !self.errors.device_lost() {
            return Ok(false);
        }

        let same_adapter = open_device(&self.adapter, &self.errors);

        let (device, queue) = match same_adapter {
            Ok(opened) => opened,
            Err(_) => {
                // The adapter went with the device: choose again.
                let adapter = pick_adapter(&self.instance, self.options, surface)?;
                let opened = open_device(&adapter, &self.errors)?;

                self.info = adapter.get_info();
                self.adapter = adapter;

                opened
            }
        };

        self.device = device;
        self.queue = queue;
        self.queue_lock = Arc::new(Mutex::new(()));

        // A different kind of adapter changes how many effects are drawn.
        self.effects = resolve_effects(self.options.effects, &self.adapter);
        self.errors.lost.store(false, Ordering::Relaxed);
        self.generation += 1;

        // The old device's pipeline cache went with it; the new one starts from what is on disk,
        // under the identity of the adapter the device is on now.
        if let Some(store) = self.pipelines.store.take() {
            let store = store.for_identity(&CacheIdentity::of(&self.info));

            self.use_pipeline_store(store);
        }

        Ok(true)
    }

    /// Keeps compiled pipelines in `dir` between runs, for at most `cap` bytes there; the default
    /// is [`PIPELINE_CACHE_CAP`](crate::gpu::PIPELINE_CACHE_CAP), 32 MiB. The least recently used files
    /// go first. Does nothing on an adapter that has no pipeline caches. Call it before any
    /// pipeline is made.
    pub fn enable_pipeline_cache(&mut self, dir: impl Into<PathBuf>, cap: u64) {
        let store = PipelineCacheStore::new(dir, &CacheIdentity::of(&self.info), cap);

        self.use_pipeline_store(store);
    }

    /// Keeps compiled pipelines as `settings` say: in its folder, within its limit, or not at all.
    /// Call it before any pipeline is made.
    pub fn apply_pipeline_cache_settings(&mut self, settings: &PipelineCacheSettings) {
        match &settings.folder {
            Some(folder) => self.enable_pipeline_cache(folder, settings.limit),
            None => self.pipelines = PipelineCaching::none(),
        }
    }

    fn use_pipeline_store(&mut self, store: PipelineCacheStore) {
        let supported = self
            .device
            .features()
            .contains(wgpu::Features::PIPELINE_CACHE);

        if !supported {
            self.keep_shaders_with_backend(store);

            return;
        }

        let stored = store.load();

        let descriptor = wgpu::PipelineCacheDescriptor {
            label: Some("elegance pipelines"),
            data: stored.as_deref(),
            // A cache the driver does not accept becomes an empty one.
            fallback: true,
        };

        // SAFETY: the data was checked against the adapter, driver and versions it was made for,
        // and its checksum, before it got here; `fallback` covers a driver that still refuses it.
        let cache = unsafe { self.device.create_pipeline_cache(&descriptor) };

        self.pipelines = PipelineCaching {
            loaded_bytes: stored.map_or(0, |data| data.len()),
            store: Some(store),
            cache: Some(cache),
            shaders: None,
            dirty: AtomicBool::new(false),
            failure_logged: AtomicBool::new(false),
        };
    }

    /// Keeps the compiled shaders of a device that has no pipeline cache in `store`, where the backend of the
    /// platform keeps them for its graphics API, and nothing otherwise.
    fn keep_shaders_with_backend(&mut self, store: PipelineCacheStore) {
        self.pipelines = PipelineCaching::none();

        let Some(backend) = super::external::backend() else {
            return;
        };

        let stored = store.load();

        if !backend.keeps_shaders(&self.adapter, &self.device, stored.as_deref()) {
            return;
        }

        self.pipelines = PipelineCaching {
            loaded_bytes: stored.map_or(0, |data| data.len()),
            store: Some(store),
            cache: None,
            shaders: Some(backend),
            dirty: AtomicBool::new(false),
            failure_logged: AtomicBool::new(false),
        };
    }

    /// The pipeline cache to give pipelines as they are made, if there is one.
    pub fn pipeline_cache(&self) -> Option<&wgpu::PipelineCache> {
        self.pipelines.cache.as_ref()
    }

    /// With `ELG_GPU_CHECKPOINTS` set, waits for the GPU and says on stderr whether the device is lost,
    /// under the name of the work that was just submitted: a device that is lost with nothing said
    /// of where is found by the last checkpoint before the one that says it. Nothing is done
    /// otherwise. The variable is read once for the process, and the loss of a device can be told by
    /// the driver a little after the wait, so a loss can show at the checkpoint after the work that
    /// took it. `work` is formatted only when the checkpoints are on.
    pub fn checkpoint(&self, work: std::fmt::Arguments<'_>) {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

        if !*ON.get_or_init(|| std::env::var_os("ELG_GPU_CHECKPOINTS").is_some()) {
            return;
        }

        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(5)),
        });

        eprintln!(
            "checkpoint: after {work}: device lost: {}, errors counted: {}",
            self.errors().device_lost(),
            self.errors().count()
        );
    }

    /// Notes that a pipeline was made, so the cache is worth saving.
    pub fn note_pipeline_made(&self) {
        self.pipelines.dirty.store(true, Ordering::Relaxed);
    }

    /// How many bytes of compiled pipelines were read from disk for this device.
    pub fn pipeline_cache_loaded_bytes(&self) -> usize {
        self.pipelines.loaded_bytes
    }

    /// Writes the pipeline cache to disk if pipelines were made since it was last written.
    /// Returns whether anything was written.
    pub fn save_pipeline_cache(&self) -> bool {
        let Some(store) = &self.pipelines.store else {
            return false;
        };

        if self.pipelines.cache.is_none() && self.pipelines.shaders.is_none() {
            return false;
        }

        if !self.pipelines.dirty.swap(false, Ordering::Relaxed) {
            return false;
        }

        let data = match (&self.pipelines.cache, &self.pipelines.shaders) {
            (Some(cache), _) => cache.get_data(),
            (None, Some(backend)) => backend.stored_shaders(&self.adapter, &self.device),
            (None, None) => None,
        };

        // Not tried again until another pipeline is made: a folder that cannot be written would
        // otherwise cost a write attempt every frame.
        let saved = data.is_some_and(|data| store.store(&data));

        if !saved && !self.pipelines.failure_logged.swap(true, Ordering::Relaxed) {
            log_error(&format!(
                "pipeline cache could not be saved to {}",
                store.path().display()
            ));
        }

        saved
    }

    /// How many times the device has been replaced. A renderer that was built for another number
    /// must drop what it made and start again.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Sets what is called, from whatever thread notices, when the device is lost. It should only
    /// wake the thread that draws, so a device lost while nothing is happening is replaced at once.
    pub fn set_loss_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        *self
            .errors
            .loss_waker
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(LossWaker(waker));
    }

    /// A way to make the device count as lost from another thread, for tests of recovery.
    pub fn loss_trigger(&self) -> Arc<dyn Fn() + Send + Sync> {
        let device = self.device.clone();
        let errors = self.errors.clone();

        Arc::new(move || {
            device.destroy();
            errors.mark_lost();
        })
    }

    /// Marks the device as lost and destroys it, for tests of recovery.
    pub fn lose_device(&self) {
        self.device.destroy();
        self.errors.mark_lost();
    }

    /// Facts about the adapter.
    pub fn info(&self) -> &wgpu::AdapterInfo {
        &self.info
    }

    /// Whether the adapter is a GPU or a CPU rasterizer.
    pub fn kind(&self) -> AdapterKind {
        kind_of(&self.info)
    }

    /// Which effects are drawn.
    pub fn effects(&self) -> Effects {
        self.effects
    }

    /// The lock serializing `queue.submit` with raw Vulkan queue operations on the current device.
    pub fn queue_lock(&self) -> &Arc<Mutex<()>> {
        &self.queue_lock
    }

    /// Submits `command_buffers` to the queue while holding [`queue_lock`](Self::queue_lock).
    pub fn submit<I: IntoIterator<Item = wgpu::CommandBuffer>>(
        &self,
        command_buffers: I,
    ) -> Option<wgpu::SubmissionIndex> {
        let _guard = self.queue_lock.lock().unwrap_or_else(|e| e.into_inner());

        self.queue.submit(command_buffers)
    }

    /// The device's error log.
    pub fn errors(&self) -> &ErrorLog {
        &self.errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_one_gpu_the_systems_own_api_is_chosen_and_a_gpu_of_its_own_before_any_api() {
        use wgpu::{Backend, DeviceType};

        let discrete = DeviceType::DiscreteGpu;
        let integrated = DeviceType::IntegratedGpu;

        // A Windows machine whose driver has both: DX12, not Vulkan.
        assert!(adapter_rank(discrete, Backend::Dx12) < adapter_rank(discrete, Backend::Vulkan));
        assert!(adapter_rank(discrete, Backend::Metal) < adapter_rank(discrete, Backend::Vulkan));
        assert!(adapter_rank(discrete, Backend::Vulkan) < adapter_rank(discrete, Backend::Gl));
        // The kind of GPU comes first: a discrete one on Vulkan before an integrated one on DX12.
        assert!(adapter_rank(discrete, Backend::Vulkan) < adapter_rank(integrated, Backend::Dx12));
    }
    use wgpu::{
        TextureFormatFeatureFlags as Flags, TextureFormatFeatures, TextureUsages as Usages,
    };

    fn features(usages: Usages, flags: Flags) -> TextureFormatFeatures {
        TextureFormatFeatures {
            allowed_usages: usages,
            flags,
        }
    }

    /// What a full desktop adapter says of the formats the effects draw into.
    fn everything(format: wgpu::TextureFormat) -> TextureFormatFeatures {
        let flags = if format == crate::gpu::MASK_FORMAT {
            Flags::MULTISAMPLE_X4
        } else {
            Flags::BLENDABLE | Flags::FILTERABLE
        };

        features(Usages::RENDER_ATTACHMENT | Usages::TEXTURE_BINDING, flags)
    }

    #[test]
    fn full_effects_that_were_asked_for_are_kept_and_those_left_to_the_adapter_are_not() {
        use AdapterKind::{Cpu, Gpu};
        use EffectsSetting::{Auto, Fewer, Full};

        // Left to the adapter: a GPU that cannot draw them gets the cheaper ones, and says so.
        assert_eq!(choose_effects(Auto, Gpu, true), (Effects::Full, false));
        assert_eq!(choose_effects(Auto, Gpu, false), (Effects::Fewer, true));
        assert_eq!(choose_effects(Auto, Cpu, true), (Effects::Fewer, false));

        // Asked for: kept, whatever the adapter can do (a test of the full effects must test them).
        assert_eq!(choose_effects(Full, Cpu, true), (Effects::Full, false));
        assert_eq!(choose_effects(Full, Gpu, false), (Effects::Full, true));
        assert_eq!(choose_effects(Fewer, Gpu, false), (Effects::Fewer, false));
    }

    #[test]
    fn an_adapter_that_cannot_render_to_float_textures_gets_the_cheaper_effects() {
        assert!(can_draw_full_effects(everything));

        // No float render target, as on many phones in WebGL.
        let no_float = |format| match format {
            wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::R16Float => {
                features(Usages::TEXTURE_BINDING, Flags::empty())
            }
            other => everything(other),
        };

        assert!(!can_draw_full_effects(no_float));

        // Float targets that cannot blend.
        let no_blend = |format| match format {
            wgpu::TextureFormat::R16Float => features(Usages::RENDER_ATTACHMENT, Flags::empty()),
            other => everything(other),
        };

        assert!(!can_draw_full_effects(no_blend));

        // No four samples for the masks of paths.
        let no_samples = |format| match format {
            crate::gpu::MASK_FORMAT => features(Usages::RENDER_ATTACHMENT, Flags::empty()),
            other => everything(other),
        };

        assert!(!can_draw_full_effects(no_samples));
    }
}
