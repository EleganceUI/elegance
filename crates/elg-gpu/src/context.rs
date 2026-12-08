//! The wgpu instance, adapter, device and queue, and what the renderer needs to know about them.

use elg_core::{Error, log_error};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Whether the adapter is a real GPU or a CPU rasterizer such as llvmpipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    /// A GPU, integrated or discrete.
    Gpu,
    /// A software rasterizer running on the CPU.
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

/// What went wrong on the device, since it was created.
#[derive(Debug, Default)]
pub struct ErrorLog {
    count: AtomicUsize,
    first: Mutex<Option<String>>,
    lost: AtomicBool,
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
}

/// A device and queue, with the facts about its adapter.
pub struct GpuContext {
    /// The instance, kept for creating surfaces.
    pub instance: wgpu::Instance,
    /// The adapter the device came from.
    pub adapter: wgpu::Adapter,
    /// The device.
    pub device: wgpu::Device,
    /// The queue.
    pub queue: wgpu::Queue,
    info: wgpu::AdapterInfo,
    effects: Effects,
    errors: Arc<ErrorLog>,
}

impl GpuContext {
    /// Creates a device. Errors the device reports later are logged and counted in
    /// [`errors`](Self::errors), never fatal.
    pub fn new(options: GpuOptions) -> Result<Self, Error> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        // A software adapter is asked for by type: the fallback flag alone does not reliably pick one.
        let software = options.prefer_software.then(|| {
            pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()))
                .into_iter()
                .find(|adapter| adapter.get_info().device_type == wgpu::DeviceType::Cpu)
        });
        let adapter = match software.flatten() {
            Some(adapter) => adapter,
            None => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            }))
            .map_err(|e| Error::gpu(format!("no graphics adapter: {e}")))?,
        };
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("elegance"),
            ..Default::default()
        }))
        .map_err(|e| Error::gpu(format!("could not create a graphics device: {e}")))?;
        let errors = Arc::new(ErrorLog::default());
        let sink = errors.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            sink.record(error.to_string())
        }));
        let lost = errors.clone();
        device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                log_error(&format!("GPU device lost ({reason:?}): {message}"));
                lost.lost.store(true, Ordering::Relaxed);
            }
        });
        let kind = if info.device_type == wgpu::DeviceType::Cpu {
            AdapterKind::Cpu
        } else {
            AdapterKind::Gpu
        };
        let effects = match (options.effects, kind) {
            (EffectsSetting::Full, _) | (EffectsSetting::Auto, AdapterKind::Gpu) => Effects::Full,
            (EffectsSetting::Fewer, _) | (EffectsSetting::Auto, AdapterKind::Cpu) => Effects::Fewer,
        };
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            info,
            effects,
            errors,
        })
    }

    /// Facts about the adapter.
    pub fn info(&self) -> &wgpu::AdapterInfo {
        &self.info
    }

    /// Whether the adapter is a GPU or a CPU rasterizer.
    pub fn kind(&self) -> AdapterKind {
        if self.info.device_type == wgpu::DeviceType::Cpu {
            AdapterKind::Cpu
        } else {
            AdapterKind::Gpu
        }
    }

    /// Which effects are drawn.
    pub fn effects(&self) -> Effects {
        self.effects
    }

    /// The device's error log.
    pub fn errors(&self) -> &ErrorLog {
        &self.errors
    }
}
