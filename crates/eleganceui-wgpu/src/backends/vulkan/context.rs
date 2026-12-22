//! The device of the producer, and what is read of it once.

use super::{Hal, IMAGE_USAGE, formats};
use crate::Error;
use ash::vk;
use std::ffi::CStr;

const MEMORY_FD: &CStr = ash::khr::external_memory_fd::NAME;
const SEMAPHORE_FD: &CStr = ash::khr::external_semaphore_fd::NAME;

pub(super) struct Context {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub raw: ash::Device,
    pub family: u32,
    pub memory: vk::PhysicalDeviceMemoryProperties,
    pub memory_fd: ash::khr::external_memory_fd::Device,
    /// Present when the device exports semaphores as descriptors, which is what lets the renderer wait
    /// for the producer on the GPU.
    pub semaphore_fd: Option<ash::khr::external_semaphore_fd::Device>,
    /// Whether an image says which formats its views are of: the renderer's image says it when
    /// this is true, and the memory must be of an image made the same way.
    pub format_list: bool,
    pub max_dimension: u32,
}

/// Opens a device on `adapter` with the extension for semaphores enabled when the adapter has it
/// (wgpu enables the one for memory itself).
pub(super) fn open_device(adapter: &wgpu::Adapter) -> Result<(wgpu::Device, wgpu::Queue), Error> {
    // SAFETY: the adapter is only read, while the guard is held.
    let hal =
        unsafe { adapter.as_hal::<Hal>() }.ok_or(Error::Unsupported(adapter.get_info().backend))?;
    let capabilities = hal.physical_device_capabilities();

    if !capabilities.supports_extension(MEMORY_FD) {
        return Err(Error::Device(
            "the device cannot share memory as file descriptors (VK_KHR_external_memory_fd)".into(),
        ));
    }

    let semaphores = capabilities.supports_extension(SEMAPHORE_FD);
    let mut required_limits = wgpu::Limits::default().or_worse_values_from(&adapter.limits());
    required_limits.max_non_sampler_bindings = required_limits.max_non_sampler_bindings.min(32_768);
    let descriptor = wgpu::DeviceDescriptor {
        label: Some("eleganceui-wgpu"),
        required_limits,
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    };
    let add = Box::new(
        move |args: wgpu::hal::vulkan::CreateDeviceCallbackArgs<'_, '_, '_>| {
            if semaphores && !args.extensions.contains(&SEMAPHORE_FD) {
                args.extensions.push(SEMAPHORE_FD);
            }
        },
    );

    // SAFETY: the callback only adds an extension that the adapter supports.
    let opened = unsafe {
        hal.open_with_callback(
            descriptor.required_features,
            &descriptor.required_limits,
            &descriptor.memory_hints,
            Some(add),
        )
    }
    .map_err(|error| Error::Device(format!("{error:?}")))?;

    drop(hal);

    // SAFETY: the device was opened on this adapter, with the features and limits of the descriptor.
    unsafe { adapter.create_device_from_hal::<Hal>(opened, &descriptor) }.map_err(Error::device)
}

impl Context {
    /// What sharing images needs of `device`: the extension for memory, and Vulkan 1.1.
    pub(super) fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, Error> {
        // SAFETY: the device and the queue are only read, while the guards are held.
        let hal =
            unsafe { device.as_hal::<Hal>() }.ok_or(Error::Unsupported(wgpu::Backend::Vulkan))?;
        let hal_queue =
            unsafe { queue.as_hal::<Hal>() }.ok_or(Error::Unsupported(wgpu::Backend::Vulkan))?;

        if hal.raw_device().handle() != hal_queue.raw_device().handle()
            || hal.raw_queue() != hal_queue.as_raw()
        {
            return Err(Error::InvalidConfig);
        }

        if !hal.enabled_device_extensions().contains(&MEMORY_FD) {
            return Err(Error::Device(
                "VK_KHR_external_memory_fd is not enabled on this device".into(),
            ));
        }

        let shared = hal.shared_instance();
        let instance = shared.raw_instance();
        let physical = hal.raw_physical_device();
        // SAFETY: the instance and the physical device are those of the device that is held.
        let properties = unsafe { instance.get_physical_device_properties(physical) };
        let version = properties.api_version.min(shared.instance_api_version());

        if version < vk::API_VERSION_1_1 {
            return Err(Error::Device("Vulkan 1.1 is needed to share images".into()));
        }

        for format in [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Bgra8Unorm,
        ] {
            check_image(instance, physical, format)?;
        }

        let raw = hal.raw_device().clone();
        let semaphore_fd = exports_semaphores(&hal, instance, physical)
            .then(|| ash::khr::external_semaphore_fd::Device::new(instance, &raw));
        let format_list = version >= vk::API_VERSION_1_2
            || hal
                .enabled_device_extensions()
                .contains(&ash::khr::image_format_list::NAME);
        // SAFETY: as above.
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
        let context = Self {
            family: hal.queue_family_index(),
            memory_fd: ash::khr::external_memory_fd::Device::new(instance, &raw),
            max_dimension: device.limits().max_texture_dimension_2d,
            raw,
            memory,
            semaphore_fd,
            format_list,
            device: device.clone(),
            queue: queue.clone(),
        };

        Ok(context)
    }
}

/// Whether the driver shares an image of the format, as the renderer rebuilds it, as memory that is
/// exported and imported as a file descriptor.
fn check_image(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: wgpu::TextureFormat,
) -> Result<(), Error> {
    let (unorm, _) = formats(format);
    let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
    let info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(unorm)
        .ty(vk::ImageType::TYPE_2D)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(IMAGE_USAGE)
        .flags(vk::ImageCreateFlags::MUTABLE_FORMAT)
        .push_next(&mut external);
    let mut shared = vk::ExternalImageFormatProperties::default();
    let mut properties = vk::ImageFormatProperties2::default().push_next(&mut shared);

    // SAFETY: the infos live until the call returns.
    unsafe {
        instance.get_physical_device_image_format_properties2(physical, &info, &mut properties)
    }
    .map_err(Error::device)?;

    let features = shared.external_memory_properties.external_memory_features;
    let both =
        vk::ExternalMemoryFeatureFlags::EXPORTABLE | vk::ExternalMemoryFeatureFlags::IMPORTABLE;

    if !features.contains(both) {
        return Err(Error::Device(
            "the driver does not share images as file descriptors".into(),
        ));
    }

    Ok(())
}

/// Whether the device was opened with the extension for semaphores and the driver exports a binary
/// semaphore as an opaque descriptor.
fn exports_semaphores(
    hal: &wgpu::hal::vulkan::Device,
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
) -> bool {
    if !hal.enabled_device_extensions().contains(&SEMAPHORE_FD) {
        return false;
    }

    let info = vk::PhysicalDeviceExternalSemaphoreInfo::default()
        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
    let mut properties = vk::ExternalSemaphoreProperties::default();

    // SAFETY: the infos live until the call returns.
    unsafe {
        instance.get_physical_device_external_semaphore_properties(physical, &info, &mut properties)
    };

    properties
        .external_semaphore_features
        .contains(vk::ExternalSemaphoreFeatureFlags::EXPORTABLE)
        && properties
            .compatible_handle_types
            .contains(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD)
}
