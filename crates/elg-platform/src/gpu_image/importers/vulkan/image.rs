//! The image of a frame, made on the device of the renderer over the memory that the producer
//! exported.

use super::Gpu;
use crate::gpu_image::VulkanOpaqueFd;
use ash::vk;
use elg_render::display::{GpuImageError, GpuImageFormat};
use std::os::fd::{BorrowedFd, IntoRawFd};

/// The formats of a frame: the one of the image, and the sRGB one that the renderer reads it in.
pub(super) struct Formats {
    pub vk: vk::Format,
    pub vk_srgb: vk::Format,
    pub wgpu: wgpu::TextureFormat,
    pub wgpu_srgb: wgpu::TextureFormat,
}

impl Formats {
    pub fn of(format: GpuImageFormat) -> Self {
        match format {
            GpuImageFormat::Rgba8 => Self {
                vk: vk::Format::R8G8B8A8_UNORM,
                vk_srgb: vk::Format::R8G8B8A8_SRGB,
                wgpu: wgpu::TextureFormat::Rgba8Unorm,
                wgpu_srgb: wgpu::TextureFormat::Rgba8UnormSrgb,
            },
            GpuImageFormat::Bgra8 => Self {
                vk: vk::Format::B8G8R8A8_UNORM,
                vk_srgb: vk::Format::B8G8R8A8_SRGB,
                wgpu: wgpu::TextureFormat::Bgra8Unorm,
                wgpu_srgb: wgpu::TextureFormat::Bgra8UnormSrgb,
            },
        }
    }
}

/// What an image is made from, all of it checked.
pub(super) struct ImageSpec {
    pub formats: Formats,
    pub width: u32,
    pub height: u32,
    pub usage: vk::ImageUsageFlags,
    pub tiling: vk::ImageTiling,
    pub handle_types: vk::ExternalMemoryHandleTypeFlags,
    pub format_list: bool,
}

/// An image and the memory bound to it, destroyed together unless they are taken.
pub(super) struct Made {
    raw: ash::Device,
    image: vk::Image,
    memory: vk::DeviceMemory,
}

impl Made {
    fn new(raw: &ash::Device, image: vk::Image) -> Self {
        Self {
            raw: raw.clone(),
            image,
            memory: vk::DeviceMemory::null(),
        }
    }

    pub fn image(&self) -> vk::Image {
        self.image
    }

    /// The image and its memory, which are not destroyed with `self`.
    pub fn into_parts(mut self) -> (vk::Image, vk::DeviceMemory) {
        let parts = (self.image, self.memory);

        self.image = vk::Image::null();
        self.memory = vk::DeviceMemory::null();

        parts
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: the handles were made on this device, and are not used by anything else until
        // they are taken, which nulls them here.
        unsafe {
            if self.memory != vk::DeviceMemory::null() {
                self.raw.free_memory(self.memory, None);
            }

            if self.image != vk::Image::null() {
                self.raw.destroy_image(self.image, None);
            }
        }
    }
}

/// Makes the image of `spec` and binds the memory of the producer to it. What the driver or the
/// payload says cannot be is an error, and nothing is left made.
pub(super) fn build(
    gpu: &Gpu,
    spec: &ImageSpec,
    payload: &VulkanOpaqueFd,
) -> Result<Made, GpuImageError> {
    let image = create(&gpu.raw, spec)?;
    let mut made = Made::new(&gpu.raw, image);

    check_requirements(gpu, image, payload)?;

    made.memory = import_memory(&gpu.raw, image, payload)?;

    // SAFETY: the image and the memory are of this device, the image has no memory yet, and the
    // memory is of a type and a size that the image's requirements were checked against.
    unsafe { gpu.raw.bind_image_memory(image, made.memory, 0) }
        .map_err(|_| GpuImageError::ImportFailed)?;

    Ok(made)
}

fn create(raw: &ash::Device, spec: &ImageSpec) -> Result<vk::Image, GpuImageError> {
    let views = [spec.formats.vk, spec.formats.vk_srgb];
    let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(spec.handle_types);
    let mut list = vk::ImageFormatListCreateInfo::default().view_formats(&views);

    let mut info = vk::ImageCreateInfo::default()
        .flags(vk::ImageCreateFlags::MUTABLE_FORMAT)
        .image_type(vk::ImageType::TYPE_2D)
        .format(spec.formats.vk)
        .extent(vk::Extent3D {
            width: spec.width,
            height: spec.height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(spec.tiling)
        .usage(spec.usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .push_next(&mut external);

    if spec.format_list {
        info = info.push_next(&mut list);
    }

    // SAFETY: the info is made of the checked fields, and what its chain points to lives until the
    // call returns.
    unsafe { raw.create_image(&info, None) }.map_err(|_| GpuImageError::ImportFailed)
}

/// Whether the memory that the payload says it has can back `image`.
fn check_requirements(
    gpu: &Gpu,
    image: vk::Image,
    payload: &VulkanOpaqueFd,
) -> Result<(), GpuImageError> {
    // SAFETY: the image is of this device.
    let needs = unsafe { gpu.raw.get_image_memory_requirements(image) };
    let index = payload.memory_type_index;
    let known = index < gpu.memory_type_count;
    let allowed = known && needs.memory_type_bits & (1 << index) != 0;

    if needs.size > payload.allocation_size || !allowed {
        return Err(GpuImageError::InvalidArgument);
    }

    Ok(())
}

/// Allocates the memory of the producer's file descriptor on this device. The driver takes the
/// descriptor it is given when it succeeds, so what it is given is a copy: the producer keeps its own.
fn import_memory(
    raw: &ash::Device,
    image: vk::Image,
    payload: &VulkanOpaqueFd,
) -> Result<vk::DeviceMemory, GpuImageError> {
    // SAFETY: the payload was validated, so the descriptor is not negative; the producer keeps it
    // open while the frame is handed over.
    let borrowed = unsafe { BorrowedFd::borrow_raw(payload.memory_fd) };
    let copy = borrowed
        .try_clone_to_owned()
        .map_err(|_| GpuImageError::ImportFailed)?;

    let mut import = vk::ImportMemoryFdInfoKHR::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD)
        .fd(std::os::fd::AsRawFd::as_raw_fd(&copy));
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);

    let mut info = vk::MemoryAllocateInfo::default()
        .allocation_size(payload.allocation_size)
        .memory_type_index(payload.memory_type_index)
        .push_next(&mut import);

    if payload.dedicated_allocation {
        info = info.push_next(&mut dedicated);
    }

    // The copy is not closed here whatever the driver says: the specification leaves a descriptor
    // that was refused to the caller, but a driver may have closed it (the software one does, for
    // memory that is not of this device), and closing it again aborts the process. A refused copy
    // is left open instead, which at worst is one descriptor that stays open for a refused frame.
    let _kept = copy.into_raw_fd();

    // SAFETY: the info points to the copy of a descriptor of memory that the payload says is of
    // this size and type.
    let memory =
        unsafe { raw.allocate_memory(&info, None) }.map_err(|_| GpuImageError::ImportFailed)?;

    Ok(memory)
}
