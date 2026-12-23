//! Direct Vulkan swapchain management with Dawn-style `oldSwapchain` retirement.
//!
//! Upstream `wgpu-hal` calls `vkDeviceWaitIdle` whenever a surface is reconfigured during resize,
//! which stalls for a full display refresh per resize step on some drivers. When the
//! `patched-wgpu-hal` feature is not enabled (and `ELG_SWAPCHAIN_RETIRE` is not `0`), this module
//! replaces `wgpu::Surface::configure` and `get_current_texture` on Linux Vulkan windows: a replaced
//! swapchain is passed as `oldSwapchain` to its successor and destroyed only after the GPU has
//! completed work submitted after its last use.

use elg_render::gpu::SwapchainMaker;

/// Number of custom Vulkan swapchains created and destroyed in this process.
pub fn stats() -> (usize, usize) {
    #[cfg(all(target_os = "linux", not(feature = "patched-wgpu-hal")))]
    {
        imp::stats()
    }

    #[cfg(not(all(target_os = "linux", not(feature = "patched-wgpu-hal"))))]
    {
        (0, 0)
    }
}

/// Returns a [`SwapchainMaker`] for custom Vulkan swapchain retirement, or `None` to use
/// `wgpu::Surface`.
pub(in crate::windowing) fn maker() -> Option<SwapchainMaker> {
    #[cfg(all(target_os = "linux", not(feature = "patched-wgpu-hal")))]
    {
        imp::maker()
    }

    #[cfg(not(all(target_os = "linux", not(feature = "patched-wgpu-hal"))))]
    {
        None
    }
}

#[cfg(all(target_os = "linux", not(feature = "patched-wgpu-hal")))]
mod imp {
    use ash::vk;
    use elg_core::log_error;
    use elg_render::display::PixelRect;
    use elg_render::gpu::{
        Blit, BlitTarget, CustomDraw, CustomDrawArgs, CustomSwapchain, GpuContext, HeldImage,
        SwapchainMaker,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;

    type Hal = wgpu::hal::api::Vulkan;

    const ACQUIRE_WAIT_TIMEOUT: Duration = Duration::from_secs(2);

    const FORMATS: [(vk::Format, wgpu::TextureFormat, wgpu::TextureFormat); 4] = [
        (
            vk::Format::B8G8R8A8_SRGB,
            wgpu::TextureFormat::Bgra8UnormSrgb,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        ),
        (
            vk::Format::R8G8B8A8_SRGB,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        ),
        (
            vk::Format::B8G8R8A8_UNORM,
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        ),
        (
            vk::Format::R8G8B8A8_UNORM,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        ),
    ];

    static SWAPCHAINS_MADE: AtomicUsize = AtomicUsize::new(0);
    static SWAPCHAINS_DESTROYED: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn stats() -> (usize, usize) {
        (
            SWAPCHAINS_MADE.load(Ordering::Relaxed),
            SWAPCHAINS_DESTROYED.load(Ordering::Relaxed),
        )
    }

    fn retiring() -> bool {
        static RETIRING: OnceLock<bool> = OnceLock::new();

        *RETIRING.get_or_init(|| std::env::var_os("ELG_SWAPCHAIN_RETIRE").is_none_or(|v| v != "0"))
    }

    fn frame_latency() -> u32 {
        static LATENCY: OnceLock<u32> = OnceLock::new();

        *LATENCY.get_or_init(|| {
            std::env::var("ELG_FRAME_LATENCY")
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
                .map_or(2, |frames| frames.clamp(1, 3))
        })
    }

    pub(super) fn maker() -> Option<SwapchainMaker> {
        if !retiring() {
            return None;
        }

        Some(Arc::new(|context, surface| {
            let swapchain = VulkanSwapchain::new(context, surface)?;

            Some(Box::new(swapchain))
        }))
    }

    struct DeviceState {
        generation: u64,
        /// Kept alive so `raw` and `swapchain_fn` remain valid while destroying swapchains during
        /// device recovery.
        wgpu_device: wgpu::Device,
        raw: ash::Device,
        swapchain_fn: ash::khr::swapchain::Device,
        physical: vk::PhysicalDevice,
        raw_queue: vk::Queue,
        queue_lock: Arc<Mutex<()>>,
        incremental_present: bool,
        has_format_list: bool,
    }

    impl DeviceState {
        fn from_context(context: &GpuContext) -> Option<Self> {
            // SAFETY: the device is only read through shared references while the guard is held.
            let hal = unsafe { context.device.as_hal::<Hal>() }?;
            let extensions = hal.enabled_device_extensions();

            if !extensions.contains(&ash::khr::swapchain::NAME) {
                return None;
            }

            let shared = hal.shared_instance();
            let raw_instance = shared.raw_instance();
            let physical = hal.raw_physical_device();
            // SAFETY: instance and physical device belong to the held device.
            let properties = unsafe { raw_instance.get_physical_device_properties(physical) };
            let api_version = properties.api_version.min(shared.instance_api_version());
            let has_format_list = api_version >= vk::API_VERSION_1_2
                || extensions.contains(&ash::khr::image_format_list::NAME);
            let incremental_present = extensions.contains(&ash::khr::incremental_present::NAME);
            let raw = hal.raw_device().clone();
            let swapchain_fn = ash::khr::swapchain::Device::new(raw_instance, &raw);
            let raw_queue = hal.raw_queue();

            drop(hal);

            Some(Self {
                generation: context.generation(),
                wgpu_device: context.device.clone(),
                raw,
                swapchain_fn,
                physical,
                raw_queue,
                queue_lock: context.queue_lock().clone(),
                incremental_present,
                has_format_list,
            })
        }
    }

    struct AcquireSlot {
        semaphore: vk::Semaphore,
        last_submit: Option<wgpu::SubmissionIndex>,
    }

    struct ActiveSwapchain {
        raw: vk::SwapchainKHR,
        images: Vec<vk::Image>,
        extent: vk::Extent2D,
        transparent: bool,
        wgpu_format: wgpu::TextureFormat,
        view_format: wgpu::TextureFormat,
        acquire_slots: Vec<AcquireSlot>,
        next_slot: usize,
        present_semaphores: Vec<vk::Semaphore>,
        last_use: Option<wgpu::SubmissionIndex>,
        drawn_size: Option<(u32, u32)>,
        held_in_flight: Arc<AtomicUsize>,
    }

    struct RetiredSwapchain {
        raw: vk::SwapchainKHR,
        acquire_semaphores: Vec<vk::Semaphore>,
        present_semaphores: Vec<vk::Semaphore>,
        handed_over: bool,
        armed: bool,
        ready: Arc<AtomicBool>,
        held_in_flight: Arc<AtomicUsize>,
    }

    impl RetiredSwapchain {
        fn can_destroy(&self) -> bool {
            self.handed_over
                && self.ready.load(Ordering::Acquire)
                && self.held_in_flight.load(Ordering::Acquire) == 0
        }
    }

    /// Decrements the swapchain's in-flight held-image count when a [`HeldImage`] is presented or
    /// dropped.
    struct HeldGuard(Arc<AtomicUsize>);

    impl Drop for HeldGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::Release);
        }
    }

    struct ChosenFormat {
        raw: vk::Format,
        raw_view: vk::Format,
        color_space: vk::ColorSpaceKHR,
        wgpu_format: wgpu::TextureFormat,
        view_format: wgpu::TextureFormat,
    }

    struct VulkanSwapchain {
        surface_fn: ash::khr::surface::Instance,
        raw_surface: vk::SurfaceKHR,
        device: Option<DeviceState>,
        active: Option<ActiveSwapchain>,
        retired: Vec<RetiredSwapchain>,
        stale: Arc<AtomicBool>,
        alive: Arc<AtomicBool>,
    }

    impl VulkanSwapchain {
        fn new(context: &GpuContext, surface: &wgpu::Surface<'static>) -> Option<Self> {
            if context.info().backend != wgpu::Backend::Vulkan {
                return None;
            }

            // SAFETY: instance and surface belong to the Vulkan backend and are only read.
            let hal_instance = unsafe { context.instance.as_hal::<Hal>() }?;
            let shared_instance = hal_instance.shared_instance();
            let surface_fn = ash::khr::surface::Instance::new(
                shared_instance.entry(),
                shared_instance.raw_instance(),
            );
            // SAFETY: surface guard is dropped before returning.
            let raw_surface = {
                let hal_surface = unsafe { surface.as_hal::<Hal>() }?;

                unsafe { hal_surface.raw_native_handle() }?
            };
            let device = DeviceState::from_context(context)?;

            Some(Self {
                surface_fn,
                raw_surface,
                device: Some(device),
                active: None,
                retired: Vec::new(),
                stale: Arc::new(AtomicBool::new(false)),
                alive: Arc::new(AtomicBool::new(true)),
            })
        }

        fn ensure_device(&mut self, context: &GpuContext) -> bool {
            let matches = self
                .device
                .as_ref()
                .is_some_and(|dev| dev.generation == context.generation());

            if matches {
                return true;
            }

            self.clear();

            let Some(device) = DeviceState::from_context(context) else {
                return false;
            };

            self.device = Some(device);
            self.alive.store(true, Ordering::Release);
            self.stale.store(false, Ordering::Release);

            true
        }

        fn collect_retired(&mut self, context: &GpuContext) {
            if self.retired.is_empty() {
                return;
            }

            let _ = context.device.poll(wgpu::PollType::Poll);

            let Some(dev) = self.device.as_ref() else {
                return;
            };

            let mut idx = 0;

            while idx < self.retired.len() {
                if self.retired[idx].can_destroy() {
                    let retired = self.retired.swap_remove(idx);

                    elg_core::elg_zone!("destroy retired swapchain");
                    // SAFETY: GPU work using this swapchain has completed, it was handed over to a
                    // successor, and no HeldImage referencing it remains alive.
                    unsafe {
                        destroy_swapchain_resources(
                            &dev.raw,
                            &dev.swapchain_fn,
                            retired.raw,
                            &retired.acquire_semaphores,
                            &retired.present_semaphores,
                        );
                    }
                } else {
                    idx += 1;
                }
            }
        }

        fn retire_active(&mut self) {
            let Some(active) = self.active.take() else {
                return;
            };

            let already_idle =
                active.last_use.is_none() && active.held_in_flight.load(Ordering::Acquire) == 0;

            self.retired.push(RetiredSwapchain {
                raw: active.raw,
                acquire_semaphores: active
                    .acquire_slots
                    .into_iter()
                    .map(|s| s.semaphore)
                    .collect(),
                present_semaphores: active.present_semaphores,
                handed_over: false,
                armed: already_idle,
                ready: Arc::new(AtomicBool::new(already_idle)),
                held_in_flight: active.held_in_flight,
            });
        }

        fn find_old_swapchain(&self) -> (Option<usize>, vk::SwapchainKHR) {
            for (idx, retired) in self.retired.iter().enumerate().rev() {
                if !retired.handed_over {
                    return (Some(idx), retired.raw);
                }
            }

            (None, vk::SwapchainKHR::null())
        }

        fn prepare(&mut self, image_size: (u32, u32), transparent: bool) -> PrepareOutcome {
            if image_size.0 == 0 || image_size.1 == 0 {
                return PrepareOutcome::Skip;
            }

            let Some(dev) = self.device.as_ref() else {
                return PrepareOutcome::Skip;
            };

            // SAFETY: instance, physical device, and surface are valid.
            let caps = match unsafe {
                self.surface_fn
                    .get_physical_device_surface_capabilities(dev.physical, self.raw_surface)
            } {
                Ok(caps) => caps,
                Err(vk::Result::ERROR_SURFACE_LOST_KHR) => return PrepareOutcome::SurfaceLost,
                Err(error) => {
                    log_error(&format!(
                        "get_physical_device_surface_capabilities failed: {error}"
                    ));

                    return PrepareOutcome::Skip;
                }
            };

            let extent = resolve_extent(&caps, image_size);

            if extent.width == 0 || extent.height == 0 {
                return PrepareOutcome::Skip;
            }

            let is_stale = self.stale.load(Ordering::Acquire);
            let reusable = !is_stale
                && self
                    .active
                    .as_ref()
                    .is_some_and(|a| a.extent == extent && a.transparent == transparent);

            if reusable {
                return PrepareOutcome::Ready;
            }

            // SAFETY: physical device and surface are valid.
            let formats = match unsafe {
                self.surface_fn
                    .get_physical_device_surface_formats(dev.physical, self.raw_surface)
            } {
                Ok(formats) => formats,
                Err(vk::Result::ERROR_SURFACE_LOST_KHR) => return PrepareOutcome::SurfaceLost,
                Err(error) => {
                    log_error(&format!(
                        "get_physical_device_surface_formats failed: {error}"
                    ));

                    return PrepareOutcome::Skip;
                }
            };

            let Some(chosen) = choose_format(&formats) else {
                log_error("the window's surface has no supported sRGB or 8-bit format");

                return PrepareOutcome::Skip;
            };

            let min_image_count = {
                let wanted = frame_latency().saturating_add(1).max(caps.min_image_count);

                if caps.max_image_count > 0 {
                    wanted.min(caps.max_image_count)
                } else {
                    wanted
                }
            };

            let pre_transform = if caps
                .supported_transforms
                .contains(vk::SurfaceTransformFlagsKHR::IDENTITY)
            {
                vk::SurfaceTransformFlagsKHR::IDENTITY
            } else {
                caps.current_transform
            };

            let composite_alpha = choose_alpha(caps.supported_composite_alpha, transparent);
            let has_format_list = dev.has_format_list;
            let raw_device = dev.raw.clone();
            let swapchain_fn = dev.swapchain_fn.clone();

            self.retire_active();
            let (old_index, old_swapchain) = self.find_old_swapchain();

            let mut flags = vk::SwapchainCreateFlagsKHR::empty();
            let view_formats = [chosen.raw, chosen.raw_view];
            let mut format_list = vk::ImageFormatListCreateInfo::default();

            let mut info = vk::SwapchainCreateInfoKHR::default()
                .surface(self.raw_surface)
                .min_image_count(min_image_count)
                .image_format(chosen.raw)
                .image_color_space(chosen.color_space)
                .image_extent(extent)
                .image_array_layers(1)
                .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
                .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                .pre_transform(pre_transform)
                .composite_alpha(composite_alpha)
                .present_mode(vk::PresentModeKHR::FIFO)
                .clipped(true)
                .old_swapchain(old_swapchain);

            if chosen.wgpu_format != chosen.view_format {
                flags |= vk::SwapchainCreateFlagsKHR::MUTABLE_FORMAT;
                info = info.flags(flags);

                if has_format_list {
                    format_list = format_list.view_formats(&view_formats);
                    info = info.push_next(&mut format_list);
                }
            }

            let created = {
                elg_core::elg_zone!("Device::create_swapchain");

                // SAFETY: create info references valid surface and optional retired old_swapchain.
                unsafe { swapchain_fn.create_swapchain(&info, None) }
            };

            let raw = match created {
                Ok(raw) => raw,
                Err(vk::Result::ERROR_SURFACE_LOST_KHR) => return PrepareOutcome::SurfaceLost,
                Err(error) => {
                    log_error(&format!("vkCreateSwapchainKHR failed: {error}"));

                    return PrepareOutcome::Skip;
                }
            };

            if let Some(idx) = old_index {
                self.retired[idx].handed_over = true;
            }

            SWAPCHAINS_MADE.fetch_add(1, Ordering::Relaxed);

            // SAFETY: `raw` was just created on `raw_device`.
            let images = match unsafe { swapchain_fn.get_swapchain_images(raw) } {
                Ok(images) => images,
                Err(error) => {
                    log_error(&format!("vkGetSwapchainImagesKHR failed: {error}"));
                    // SAFETY: `raw` has no images in use.
                    unsafe { swapchain_fn.destroy_swapchain(raw, None) };
                    SWAPCHAINS_DESTROYED.fetch_add(1, Ordering::Relaxed);

                    return PrepareOutcome::Skip;
                }
            };

            let Some((acquire_slots, present_semaphores)) =
                create_semaphores(&raw_device, images.len())
            else {
                // SAFETY: `raw` has no images in use.
                unsafe { swapchain_fn.destroy_swapchain(raw, None) };
                SWAPCHAINS_DESTROYED.fetch_add(1, Ordering::Relaxed);

                return PrepareOutcome::Skip;
            };

            self.stale.store(false, Ordering::Release);
            self.active = Some(ActiveSwapchain {
                raw,
                images,
                extent,
                transparent,
                wgpu_format: chosen.wgpu_format,
                view_format: chosen.view_format,
                acquire_slots,
                next_slot: 0,
                present_semaphores,
                last_use: None,
                drawn_size: None,
                held_in_flight: Arc::new(AtomicUsize::new(0)),
            });

            PrepareOutcome::Ready
        }

        fn acquire_next(
            &mut self,
            context: &GpuContext,
        ) -> Result<(u32, usize, vk::Semaphore, vk::Semaphore), AcquireError> {
            let dev = self.device.as_ref().ok_or(AcquireError::Skip)?;
            let active = self.active.as_mut().ok_or(AcquireError::Skip)?;
            let slot_index = active.next_slot;
            let slot = &active.acquire_slots[slot_index];

            if let Some(last_submit) = slot.last_submit.clone() {
                let _ = context.device.poll(wgpu::PollType::Wait {
                    submission_index: Some(last_submit),
                    timeout: Some(ACQUIRE_WAIT_TIMEOUT),
                });
            }

            let acquired = {
                elg_core::elg_zone!("vkAcquireNextImageKHR");

                // SAFETY: `slot.semaphore` is idle after waiting on `slot.last_submit`.
                unsafe {
                    dev.swapchain_fn.acquire_next_image(
                        active.raw,
                        u64::MAX,
                        slot.semaphore,
                        vk::Fence::null(),
                    )
                }
            };

            let (image_index, suboptimal) = match acquired {
                Ok(pair) => pair,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => return Err(AcquireError::OutOfDate),
                Err(vk::Result::ERROR_SURFACE_LOST_KHR) => return Err(AcquireError::SurfaceLost),
                Err(error) => {
                    log_error(&format!("vkAcquireNextImageKHR failed: {error}"));

                    return Err(AcquireError::Skip);
                }
            };

            if suboptimal {
                self.stale.store(true, Ordering::Release);
            }

            let acquire_sem = slot.semaphore;
            let present_sem = active.present_semaphores[image_index as usize];
            active.next_slot = (slot_index + 1) % active.acquire_slots.len();

            Ok((image_index, slot_index, acquire_sem, present_sem))
        }
    }

    enum PrepareOutcome {
        Ready,
        Skip,
        SurfaceLost,
    }

    enum AcquireError {
        OutOfDate,
        SurfaceLost,
        Skip,
    }

    impl CustomSwapchain for VulkanSwapchain {
        fn draw(
            &mut self,
            context: &GpuContext,
            blit: &mut Blit,
            args: CustomDrawArgs<'_>,
        ) -> CustomDraw {
            if !self.ensure_device(context) {
                return CustomDraw::Skipped;
            }

            self.collect_retired(context);

            let image_size = (args.image.width, args.image.height);
            let mut acquired = None;

            for attempt in 0..2 {
                match self.prepare(image_size, args.transparent) {
                    PrepareOutcome::Ready => {}
                    PrepareOutcome::Skip => return CustomDraw::Skipped,
                    PrepareOutcome::SurfaceLost => {
                        self.clear();

                        return CustomDraw::SurfaceLost;
                    }
                }

                match self.acquire_next(context) {
                    Ok(info) => {
                        acquired = Some(info);
                        break;
                    }
                    Err(AcquireError::OutOfDate) if attempt == 0 => {
                        self.stale.store(true, Ordering::Release);
                    }
                    Err(AcquireError::SurfaceLost) => {
                        self.clear();

                        return CustomDraw::SurfaceLost;
                    }
                    Err(AcquireError::OutOfDate | AcquireError::Skip) => {
                        return CustomDraw::Skipped;
                    }
                }
            }

            let Some((image_index, slot_index, acquire_sem, present_sem)) = acquired else {
                return CustomDraw::Skipped;
            };

            let Some(dev) = self.device.as_ref() else {
                return CustomDraw::Skipped;
            };
            let Some(active) = self.active.as_ref() else {
                return CustomDraw::Skipped;
            };

            let vk_image = active.images[image_index as usize];
            let extent = active.extent;
            let wgpu_format = active.wgpu_format;
            let view_format = active.view_format;
            let swapchain_raw = active.raw;
            let view_formats = if wgpu_format == view_format {
                Vec::new()
            } else {
                vec![view_format]
            };

            let texture = wrap_swapchain_image(
                &context.device,
                vk_image,
                extent,
                wgpu_format,
                &view_formats,
            );

            let Some(texture) = texture else {
                self.stale.store(true, Ordering::Release);

                return CustomDraw::Skipped;
            };

            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(view_format),
                ..Default::default()
            });

            let mut encoder =
                context
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("custom swapchain blit"),
                    });

            let area = (
                image_size.0.min(extent.width),
                image_size.1.min(extent.height),
            );

            {
                elg_core::elg_zone!("copy to the surface");

                blit.draw_into(
                    context,
                    &mut encoder,
                    &args.image.view,
                    BlitTarget {
                        view: &view,
                        format: view_format,
                        area,
                        margin: args.margin,
                    },
                );
            }

            encoder.transition_resources(
                std::iter::empty(),
                std::iter::once(wgpu::TextureTransition {
                    texture: &texture,
                    selector: None,
                    state: wgpu::TextureUses::PRESENT,
                }),
            );

            let finished = encoder.finish();

            let (submitted, pending_retire) = {
                elg_core::elg_zone!("gpu submit: swapchain blit");

                let _guard = dev.queue_lock.lock().unwrap_or_else(|e| e.into_inner());
                let staged = {
                    // SAFETY: queue guard is dropped before `submit`.
                    let Some(hal_queue) = (unsafe { context.queue.as_hal::<Hal>() }) else {
                        return CustomDraw::Skipped;
                    };

                    hal_queue.add_wait_semaphore(
                        acquire_sem,
                        None,
                        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                    );
                    hal_queue.add_signal_semaphore(present_sem, None);
                    true
                };

                if !staged {
                    return CustomDraw::Skipped;
                }

                // Only arm retired swapchains whose HeldImage has already been presented or dropped
                // while holding `queue_lock`, guaranteeing this submission runs after their present.
                let pending_retire: Vec<Arc<AtomicBool>> = self
                    .retired
                    .iter_mut()
                    .filter(|r| !r.armed && r.held_in_flight.load(Ordering::Acquire) == 0)
                    .map(|r| {
                        r.armed = true;

                        r.ready.clone()
                    })
                    .collect();

                let submitted = context.queue.submit([finished]);

                (submitted, pending_retire)
            };

            if !pending_retire.is_empty() {
                context.queue.on_submitted_work_done(move || {
                    for flag in pending_retire {
                        flag.store(true, Ordering::Release);
                    }
                });
            }

            let Some(dev) = self.device.as_ref() else {
                return CustomDraw::Skipped;
            };
            let incremental_present = dev.incremental_present;
            let swapchain_fn = dev.swapchain_fn.clone();
            let raw_queue = dev.raw_queue;
            let queue_lock = dev.queue_lock.clone();

            let resized = {
                let Some(active) = self.active.as_mut() else {
                    return CustomDraw::Skipped;
                };

                active.acquire_slots[slot_index].last_submit = submitted.clone();
                active.last_use = submitted;
                active.drawn_size.replace(image_size) != Some(image_size)
            };

            let damage_rects = if incremental_present && !resized && !args.damage.is_empty() {
                build_damage_rects(args.damage, extent.width, extent.height)
            } else {
                Vec::new()
            };

            let Some(active) = self.active.as_ref() else {
                return CustomDraw::Skipped;
            };

            let alive = self.alive.clone();
            let stale = self.stale.clone();

            active.held_in_flight.fetch_add(1, Ordering::Relaxed);
            let held_guard = HeldGuard(active.held_in_flight.clone());

            CustomDraw::Ready(HeldImage::new(move || {
                let _held_guard = held_guard;
                let _guard = queue_lock.lock().unwrap_or_else(|e| e.into_inner());

                if !alive.load(Ordering::Acquire) {
                    return;
                }

                let wait = [present_sem];
                let swapchains = [swapchain_raw];
                let indices = [image_index];
                let mut info = vk::PresentInfoKHR::default()
                    .wait_semaphores(&wait)
                    .swapchains(&swapchains)
                    .image_indices(&indices);

                let regions_slice;
                let mut present_regions;

                if !damage_rects.is_empty() {
                    regions_slice = [vk::PresentRegionKHR::default().rectangles(&damage_rects)];
                    present_regions = vk::PresentRegionsKHR::default().regions(&regions_slice);
                    info = info.push_next(&mut present_regions);
                }

                // SAFETY: queue_lock serializes queue access, `alive` guarantees the swapchain and
                // semaphore have not been destroyed, and `present_sem` was signaled by the submit
                // that wrote this image.
                let result = unsafe { swapchain_fn.queue_present(raw_queue, &info) };

                match result {
                    Ok(false) => {}
                    Ok(true) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                        stale.store(true, Ordering::Release);
                    }
                    Err(error) => {
                        log_error(&format!("vkQueuePresentKHR failed: {error}"));
                        stale.store(true, Ordering::Release);
                    }
                }
            }))
        }

        fn discarded_held(&mut self) {
            // An unpresented image leaves its index acquired and its present semaphore signaled;
            // retiring and recreating the swapchain resets both without calling vkDeviceWaitIdle.
            self.stale.store(true, Ordering::Release);
        }

        fn clear(&mut self) {
            let Some(dev) = self.device.as_ref() else {
                return;
            };

            {
                let _guard = dev.queue_lock.lock().unwrap_or_else(|e| e.into_inner());
                self.alive.store(false, Ordering::Release);

                if self.active.is_none() && self.retired.is_empty() {
                    return;
                }

                elg_core::elg_zone!("vkDeviceWaitIdle (clear swapchains)");
                // SAFETY: `queue_lock` is held and `dev.wgpu_device` keeps `dev.raw` alive.
                let _ = unsafe { dev.raw.device_wait_idle() };
            }

            // Let wgpu-core drop completed command buffers and destroy their VkImageViews before
            // destroying the swapchains that own the underlying VkImages.
            let _ = dev.wgpu_device.poll(wgpu::PollType::Poll);

            if let Some(active) = self.active.take() {
                let acquire_sems: Vec<vk::Semaphore> = active
                    .acquire_slots
                    .into_iter()
                    .map(|s| s.semaphore)
                    .collect();
                // SAFETY: device is idle.
                unsafe {
                    destroy_swapchain_resources(
                        &dev.raw,
                        &dev.swapchain_fn,
                        active.raw,
                        &acquire_sems,
                        &active.present_semaphores,
                    );
                }
            }

            for retired in self.retired.drain(..) {
                // SAFETY: device is idle.
                unsafe {
                    destroy_swapchain_resources(
                        &dev.raw,
                        &dev.swapchain_fn,
                        retired.raw,
                        &retired.acquire_semaphores,
                        &retired.present_semaphores,
                    );
                }
            }
        }
    }

    impl Drop for VulkanSwapchain {
        fn drop(&mut self) {
            self.clear();
        }
    }

    fn resolve_extent(caps: &vk::SurfaceCapabilitiesKHR, image_size: (u32, u32)) -> vk::Extent2D {
        if caps.current_extent.width != u32::MAX && caps.current_extent.height != u32::MAX {
            return caps.current_extent;
        }

        vk::Extent2D {
            width: image_size
                .0
                .clamp(caps.min_image_extent.width, caps.max_image_extent.width),
            height: image_size
                .1
                .clamp(caps.min_image_extent.height, caps.max_image_extent.height),
        }
    }

    fn choose_format(available: &[vk::SurfaceFormatKHR]) -> Option<ChosenFormat> {
        for (raw, wgpu_format, view_format) in FORMATS {
            let found = available
                .iter()
                .find(|f| f.format == raw && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR);

            if let Some(surface_format) = found {
                let raw_view = if wgpu_format == view_format {
                    raw
                } else {
                    match view_format {
                        wgpu::TextureFormat::Bgra8UnormSrgb => vk::Format::B8G8R8A8_SRGB,
                        wgpu::TextureFormat::Rgba8UnormSrgb => vk::Format::R8G8B8A8_SRGB,
                        _ => raw,
                    }
                };

                return Some(ChosenFormat {
                    raw: surface_format.format,
                    raw_view,
                    color_space: surface_format.color_space,
                    wgpu_format,
                    view_format,
                });
            }
        }

        None
    }

    fn choose_alpha(
        supported: vk::CompositeAlphaFlagsKHR,
        transparent: bool,
    ) -> vk::CompositeAlphaFlagsKHR {
        let order = if transparent {
            [
                vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
                vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
                vk::CompositeAlphaFlagsKHR::OPAQUE,
                vk::CompositeAlphaFlagsKHR::INHERIT,
            ]
        } else {
            [
                vk::CompositeAlphaFlagsKHR::OPAQUE,
                vk::CompositeAlphaFlagsKHR::INHERIT,
                vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
                vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
            ]
        };

        order
            .into_iter()
            .find(|mode| supported.contains(*mode))
            .unwrap_or(vk::CompositeAlphaFlagsKHR::OPAQUE)
    }

    fn create_semaphores(
        device: &ash::Device,
        count: usize,
    ) -> Option<(Vec<AcquireSlot>, Vec<vk::Semaphore>)> {
        let info = vk::SemaphoreCreateInfo::default();
        let mut acquire_slots = Vec::with_capacity(count);
        let mut present_semaphores = Vec::with_capacity(count);

        for _ in 0..count {
            // SAFETY: valid device and default semaphore create info.
            let Ok(semaphore) = (unsafe { device.create_semaphore(&info, None) }) else {
                destroy_semaphores(
                    device,
                    &acquire_slots
                        .iter()
                        .map(|s: &AcquireSlot| s.semaphore)
                        .collect::<Vec<_>>(),
                );
                destroy_semaphores(device, &present_semaphores);

                return None;
            };

            acquire_slots.push(AcquireSlot {
                semaphore,
                last_submit: None,
            });
        }

        for _ in 0..count {
            // SAFETY: valid device and default semaphore create info.
            let Ok(semaphore) = (unsafe { device.create_semaphore(&info, None) }) else {
                destroy_semaphores(
                    device,
                    &acquire_slots
                        .iter()
                        .map(|s| s.semaphore)
                        .collect::<Vec<_>>(),
                );
                destroy_semaphores(device, &present_semaphores);

                return None;
            };

            present_semaphores.push(semaphore);
        }

        Some((acquire_slots, present_semaphores))
    }

    fn destroy_semaphores(device: &ash::Device, semaphores: &[vk::Semaphore]) {
        for &semaphore in semaphores {
            // SAFETY: caller guarantees the semaphore is no longer in use.
            unsafe { device.destroy_semaphore(semaphore, None) };
        }
    }

    unsafe fn destroy_swapchain_resources(
        device: &ash::Device,
        swapchain_fn: &ash::khr::swapchain::Device,
        swapchain: vk::SwapchainKHR,
        acquire_semaphores: &[vk::Semaphore],
        present_semaphores: &[vk::Semaphore],
    ) {
        destroy_semaphores(device, acquire_semaphores);
        destroy_semaphores(device, present_semaphores);
        // SAFETY: caller guarantees no GPU work or HeldImage uses this swapchain.
        unsafe { swapchain_fn.destroy_swapchain(swapchain, None) };
        SWAPCHAINS_DESTROYED.fetch_add(1, Ordering::Relaxed);
    }

    fn wrap_swapchain_image(
        device: &wgpu::Device,
        vk_image: vk::Image,
        extent: vk::Extent2D,
        format: wgpu::TextureFormat,
        view_formats: &[wgpu::TextureFormat],
    ) -> Option<wgpu::Texture> {
        let size = wgpu::Extent3d {
            width: extent.width,
            height: extent.height,
            depth_or_array_layers: 1,
        };
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("custom swapchain image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUses::COLOR_TARGET,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            view_formats: view_formats.to_vec(),
            texture_binding_view_dimension: None,
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("custom swapchain image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats,
            texture_binding_view_dimension: None,
        };

        // SAFETY: `device` is a Vulkan device; the no-op drop guard prevents wgpu-hal from
        // calling `vkDestroyImage` on a swapchain-owned image.
        let hal_texture = unsafe {
            let hal_device = device.as_hal::<Hal>()?;

            hal_device.texture_from_raw(
                vk_image,
                &hal_desc,
                Some(Box::new(|| {})),
                wgpu::hal::vulkan::TextureMemory::External,
            )
        };

        // SAFETY: the acquired swapchain image is alive until presented or swapchain destruction.
        Some(unsafe {
            device.create_texture_from_hal::<Hal>(
                hal_texture,
                &desc,
                wgpu::TextureUses::UNINITIALIZED,
                true,
            )
        })
    }

    fn build_damage_rects(damage: &[PixelRect], width: u32, height: u32) -> Vec<vk::RectLayerKHR> {
        damage
            .iter()
            .filter_map(|rect| {
                let x0 = rect.x.max(0) as u64;
                let y0 = rect.y.max(0) as u64;
                let x1 =
                    (i64::from(rect.x) + i64::from(rect.width)).clamp(0, i64::from(width)) as u64;
                let y1 =
                    (i64::from(rect.y) + i64::from(rect.height)).clamp(0, i64::from(height)) as u64;

                (x1 > x0 && y1 > y0).then_some(vk::RectLayerKHR {
                    offset: vk::Offset2D {
                        x: x0 as i32,
                        y: y0 as i32,
                    },
                    extent: vk::Extent2D {
                        width: (x1 - x0) as u32,
                        height: (y1 - y0) as u32,
                    },
                    layer: 0,
                })
            })
            .collect()
    }
}
