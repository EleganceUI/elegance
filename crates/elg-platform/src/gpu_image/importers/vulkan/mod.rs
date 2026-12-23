//! Imports the memory of a Vulkan frame, exported by its producer as an opaque file descriptor, into
//! a texture of the Vulkan device that wgpu made for the renderer.
//!
//! wgpu-hal is reached through `wgpu::hal`, and the image is made with ash on the same `VkDevice`:
//! no create-info of the producer is used, the image is rebuilt from the checked fields of the
//! payload. Ownership of the image moves between the producer's queue family and ours with barriers
//! that this importer records itself, one when the frame is accepted and one when it is let go of.

mod barrier;
mod image;
mod retire;
mod semaphore;

use crate::gpu_image::VulkanOpaqueFd;
use ash::vk;
use elg_render::display::{
    ExternalFrame, ExternalImporter, GpuImageError, ImportRequest, ReleaseDelivery,
};
use elg_render::gpu::{ExternalBackend, GpuContext, ImportedTexture, Retire};
use image::{Formats, ImageSpec, Made};
use retire::Job;
use semaphore::ProducerWait;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::task::{Context, Poll, Waker};

type Hal = wgpu::hal::api::Vulkan;

/// Makes the importer for the device of a context: one that imports when the device is a Vulkan one
/// that can, and answers `Unsupported` when it is not.
pub(in crate::gpu_image) struct VulkanBackend;

impl ExternalBackend for VulkanBackend {
    fn importer_for(&self, context: &GpuContext) -> Option<Arc<dyn ExternalImporter>> {
        match VulkanImporter::new(context) {
            Ok(importer) => Some(Arc::new(importer)),
            Err(error) => Some(Arc::new(Refuses(error))),
        }
    }

    /// Opens the device with `VK_KHR_external_semaphore_fd` enabled when the adapter has it, which
    /// wgpu does not enable: it is how a frame waits for the semaphore of its producer.
    fn open_device(
        &self,
        adapter: &wgpu::Adapter,
        descriptor: &wgpu::DeviceDescriptor<'_>,
    ) -> Option<Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError>> {
        let name = ash::khr::external_semaphore_fd::NAME;

        // SAFETY: the adapter is only read, while the guard is held.
        let hal = unsafe { adapter.as_hal::<Hal>() }?;

        if !hal.physical_device_capabilities().supports_extension(name) {
            return None;
        }

        let add = Box::new(
            move |args: wgpu::hal::vulkan::CreateDeviceCallbackArgs<'_, '_, '_>| {
                if !args.extensions.contains(&name) {
                    args.extensions.push(name);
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
        .ok()?;

        drop(hal);

        // SAFETY: the device was opened on this adapter, with the features the descriptor asks for.
        Some(unsafe { adapter.create_device_from_hal::<Hal>(opened, descriptor) })
    }
}

/// The importer of a device that cannot import this payload.
struct Refuses(GpuImageError);

impl ExternalImporter for Refuses {
    fn import(&self, _: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        Err(self.0)
    }
}

/// The device the frames are imported for, and what is read of it once.
struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub(super) queue_lock: Arc<std::sync::Mutex<()>>,
    /// Valid as long as `device` is: wgpu keeps the `VkDevice` until the last handle of it goes.
    raw: ash::Device,
    family: u32,
    memory_type_count: u32,
    /// Whether an image can say which formats its views are of.
    format_list: bool,
    max_dimension: u32,
    /// Importing the semaphore of a producer, where the device has the extension for it and it
    /// takes opaque file descriptors.
    semaphore_fd: Option<ash::khr::external_semaphore_fd::Device>,
    generation: u64,
    /// One import at a time: the error scopes it uses belong to the device, not the thread.
    importing: std::sync::Mutex<()>,
}

struct VulkanImporter {
    gpu: Arc<Gpu>,
    retirer: Sender<Job>,
}

impl VulkanImporter {
    fn new(context: &GpuContext) -> Result<Self, GpuImageError> {
        if context.adapter.get_info().backend != wgpu::Backend::Vulkan {
            return Err(GpuImageError::Unsupported);
        }

        let gpu = Arc::new(Gpu::of(context)?);
        let retirer = retire::spawn().map_err(|_| GpuImageError::DeviceUnavailable)?;

        Ok(Self { gpu, retirer })
    }

    /// The texture for the memory of `made`, and the view of it that reads colour as sRGB.
    fn wrap(
        &self,
        spec: &ImageSpec,
        made: Made,
    ) -> Result<(wgpu::Texture, wgpu::TextureView), GpuImageError> {
        let texture = self.gpu.texture_from_raw(spec, made)?;
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(spec.formats.wgpu_srgb),
            ..Default::default()
        });

        Ok((texture, view))
    }

    /// Takes the ownership of the image from the producer, and leaves it ready to be sampled.
    ///
    /// The submission waits for `wait`, the semaphore that the producer's writes signal, when there
    /// is one: what is submitted after it on the queue is after the writes. When it is not
    /// submitted, the semaphore is taken back and destroyed, if no submission took it.
    fn acquire(
        &self,
        image: vk::Image,
        payload: &VulkanOpaqueFd,
        wait: Option<ProducerWait>,
    ) -> Result<Option<ProducerWait>, GpuImageError> {
        let from = vk::ImageLayout::from_raw(payload.old_layout);
        let to = vk::ImageLayout::from_raw(payload.new_layout);
        let semaphore = wait.as_ref().map(ProducerWait::raw);

        let submitted = barrier::submit(&self.gpu, semaphore, |raw, commands| {
            barrier::record_acquire(raw, commands, image, self.gpu.family, from, to)
        });

        match submitted {
            Some(_) => Ok(wait),
            None => {
                if let Some(wait) = wait {
                    wait.withdraw(&self.gpu);
                }

                Err(GpuImageError::ImportFailed)
            }
        }
    }

    /// What is done when the frame is let go of: the job goes to the thread that gives the image
    /// back, which keeps the texture alive until then.
    fn retire_with(
        &self,
        texture: wgpu::Texture,
        image: vk::Image,
        layout: i32,
        wait: Option<ProducerWait>,
    ) -> Retire {
        let gpu = self.gpu.clone();
        let sender = self.retirer.clone();

        Box::new(move |release: ReleaseDelivery| {
            let layout = vk::ImageLayout::from_raw(layout);
            let job = Job {
                gpu,
                texture,
                image,
                layout,
                wait,
                release,
            };

            // A thread that is gone drops the job, and with it the delivery, which says that
            // synchronization failed.
            let _ = sender.send(job);
        })
    }
}

impl ExternalImporter for VulkanImporter {
    fn import(&self, request: &ImportRequest<'_>) -> Result<Box<dyn ExternalFrame>, GpuImageError> {
        let payload = request
            .native
            .as_any()
            .downcast_ref::<VulkanOpaqueFd>()
            .ok_or(GpuImageError::Unsupported)?;

        request.native.validate()?;

        // A semaphore to wait for needs a device that can import one: refused before anything is made.
        if payload.producer_fence_fd.is_some() && self.gpu.semaphore_fd.is_none() {
            return Err(GpuImageError::Unsupported);
        }

        let _one = self.gpu.importing.lock().unwrap_or_else(|e| e.into_inner());
        let spec = self.gpu.spec(request, payload)?;
        let made = image::build(&self.gpu, &spec, payload)?;
        let image = made.image();
        let (texture, view) = self.gpu.scoped(|| self.wrap(&spec, made))??;

        // The last step that can fail before the acquire, which takes it: a frame that is refused
        // leaves the signal of the producer as it is, and is not waited for.
        let wait = payload
            .producer_fence_fd
            .map(|fd| ProducerWait::import(&self.gpu, fd))
            .transpose()?;
        let wait = self.acquire(image, payload, wait)?;

        let retire = self.retire_with(texture.clone(), image, payload.new_layout, wait);
        let imported = ImportedTexture::new(self.gpu.generation, texture, view, retire);

        Ok(Box::new(imported))
    }
}

impl Gpu {
    fn of(context: &GpuContext) -> Result<Self, GpuImageError> {
        // SAFETY: the device is only read through shared references, while the guard is held.
        let hal = unsafe { context.device.as_hal::<Hal>() }.ok_or(GpuImageError::Unsupported)?;
        let memory_fd = ash::khr::external_memory_fd::NAME;

        if !hal.enabled_device_extensions().contains(&memory_fd) {
            return Err(GpuImageError::Unsupported);
        }

        let shared = hal.shared_instance();
        let instance = shared.raw_instance();
        let physical = hal.raw_physical_device();
        // SAFETY: the instance and the physical device are those of the device that is held.
        let properties = unsafe { instance.get_physical_device_properties(physical) };
        // SAFETY: as above.
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
        let version = properties.api_version.min(shared.instance_api_version());

        // Dedicated allocations and the format list of an image need what Vulkan 1.1 and 1.2 made
        // part of it, or the extension for the list.
        let format_list = version >= vk::API_VERSION_1_2
            || hal
                .enabled_device_extensions()
                .contains(&ash::khr::image_format_list::NAME);

        if version < vk::API_VERSION_1_1 {
            return Err(GpuImageError::Unsupported);
        }

        Ok(Self {
            device: context.device.clone(),
            queue: context.queue.clone(),
            queue_lock: context.queue_lock().clone(),
            raw: hal.raw_device().clone(),
            family: hal.queue_family_index(),
            memory_type_count: memory.memory_type_count,
            format_list,
            max_dimension: context.device.limits().max_texture_dimension_2d,
            semaphore_fd: semaphore_fd(&hal, instance, physical),
            generation: context.generation(),
            importing: std::sync::Mutex::new(()),
        })
    }

    /// What the image is made of, when the frame can be imported at all.
    fn spec(
        &self,
        request: &ImportRequest<'_>,
        payload: &VulkanOpaqueFd,
    ) -> Result<ImageSpec, GpuImageError> {
        let (width, height) = (request.width, request.height);

        if width == 0 || height == 0 || width > self.max_dimension || height > self.max_dimension {
            return Err(GpuImageError::InvalidArgument);
        }

        Ok(ImageSpec {
            formats: Formats::of(request.format),
            width,
            height,
            usage: vk::ImageUsageFlags::from_raw(payload.image_usage),
            tiling: vk::ImageTiling::from_raw(payload.image_tiling),
            handle_types: vk::ExternalMemoryHandleTypeFlags::from_raw(
                payload.external_handle_types,
            ),
            format_list: self.format_list,
        })
    }

    /// Wraps the image and its memory as a texture of wgpu, which owns both from now on.
    fn texture_from_raw(
        &self,
        spec: &ImageSpec,
        made: Made,
    ) -> Result<wgpu::Texture, GpuImageError> {
        let size = wgpu::Extent3d {
            width: spec.width,
            height: spec.height,
            depth_or_array_layers: 1,
        };
        let hal_desc = wgpu::hal::TextureDescriptor {
            label: Some("gpu image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: spec.formats.wgpu,
            usage: wgpu::TextureUses::RESOURCE,
            memory_flags: wgpu::hal::MemoryFlags::empty(),
            texture_binding_view_dimension: None,
            view_formats: vec![spec.formats.wgpu_srgb],
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("gpu image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: spec.formats.wgpu,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            texture_binding_view_dimension: None,
            view_formats: &[spec.formats.wgpu_srgb],
        };

        // SAFETY: the device is only read, while the guard is held.
        let hal = unsafe { self.device.as_hal::<Hal>() }.ok_or(GpuImageError::DeviceUnavailable)?;

        // From here the image and its memory are wgpu-hal's, and it frees them if wgpu refuses.
        let (image, memory) = made.into_parts();
        let memory = wgpu::hal::vulkan::TextureMemory::Dedicated(memory);

        // SAFETY: the image was made as `hal_desc` says, on this device, and nothing else owns it or
        // its memory: that is handed over with it.
        let hal_texture = unsafe { hal.texture_from_raw(image, &hal_desc, None, memory) };

        // SAFETY: the texture is of this device and was made as `desc` says. Its contents are the
        // producer's: it is cleared by no one, and is in the layout that sampling needs.
        let texture = unsafe {
            self.device.create_texture_from_hal::<Hal>(
                hal_texture,
                &desc,
                wgpu::TextureUses::RESOURCE,
                true,
            )
        };

        Ok(texture)
    }

    /// Runs `make`, and turns what wgpu found wrong with it into an error instead of letting the
    /// device report it.
    fn scoped<T>(&self, make: impl FnOnce() -> T) -> Result<T, GpuImageError> {
        let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let made = make();
        let invalid = ready(validation.pop());
        let exhausted = ready(memory.pop());
        let internal_err = ready(internal.pop());

        match (invalid, exhausted, internal_err) {
            (Some(None), Some(None), Some(None)) => Ok(made),
            _ => Err(GpuImageError::ImportFailed),
        }
    }
}

/// The functions to import the semaphore of a producer, when the device was opened with the extension
/// for them and the driver imports an opaque file descriptor as a semaphore.
fn semaphore_fd(
    hal: &wgpu::hal::vulkan::Device,
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
) -> Option<ash::khr::external_semaphore_fd::Device> {
    if !hal
        .enabled_device_extensions()
        .contains(&ash::khr::external_semaphore_fd::NAME)
    {
        return None;
    }

    let info = vk::PhysicalDeviceExternalSemaphoreInfo::default()
        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
    let mut properties = vk::ExternalSemaphoreProperties::default();

    // SAFETY: the instance and the physical device are those of the device that is held.
    unsafe {
        instance.get_physical_device_external_semaphore_properties(physical, &info, &mut properties)
    };

    properties
        .external_semaphore_features
        .contains(vk::ExternalSemaphoreFeatureFlags::IMPORTABLE)
        .then(|| ash::khr::external_semaphore_fd::Device::new(instance, hal.raw_device()))
}

/// The value of a future that wgpu has already finished, or none.
fn ready<T>(future: impl std::future::Future<Output = T>) -> Option<T> {
    let mut future = std::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());

    match future.as_mut().poll(&mut context) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::gpu_image::payloads::vulkan_fd::raw;
    use ash::vk;

    #[test]
    fn the_raw_values_of_a_payload_are_those_of_vulkan() {
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;

        assert_eq!(
            raw::IMAGE_USAGE_SAMPLED | raw::IMAGE_USAGE_TRANSFER_DST,
            usage.as_raw()
        );
        assert_eq!(
            raw::IMAGE_CREATE_MUTABLE_FORMAT,
            vk::ImageCreateFlags::MUTABLE_FORMAT.as_raw()
        );
        assert_eq!(raw::TILING_OPTIMAL, vk::ImageTiling::OPTIMAL.as_raw());
        assert_eq!(raw::TILING_LINEAR, vk::ImageTiling::LINEAR.as_raw());
        assert_eq!(
            raw::HANDLE_TYPE_OPAQUE_FD,
            vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD.as_raw()
        );
        assert_eq!(
            raw::HANDLE_TYPE_DMA_BUF,
            vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT.as_raw()
        );
        assert_eq!(raw::LAYOUT_UNDEFINED, vk::ImageLayout::UNDEFINED.as_raw());
        assert_eq!(raw::LAYOUT_GENERAL, vk::ImageLayout::GENERAL.as_raw());
        assert_eq!(
            raw::LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL.as_raw()
        );
        assert_eq!(
            raw::LAYOUT_TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL.as_raw()
        );
        assert_eq!(
            raw::LAYOUT_PREINITIALIZED,
            vk::ImageLayout::PREINITIALIZED.as_raw()
        );
        assert_eq!(
            raw::LAYOUT_PRESENT_SRC,
            vk::ImageLayout::PRESENT_SRC_KHR.as_raw()
        );
        assert_eq!(
            raw::LAYOUT_ATTACHMENT_OPTIMAL,
            vk::ImageLayout::ATTACHMENT_OPTIMAL.as_raw()
        );
    }
}
