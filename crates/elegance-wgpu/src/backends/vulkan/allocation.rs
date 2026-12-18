//! The memory of one frame: an image that is exported as a descriptor, the descriptor, and the
//! semaphore that signals the end of the work.

use super::context::Context;
use super::{IMAGE_USAGE, formats};
use crate::{Config, Error};
use ash::vk;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;

/// What the GPU may use of a frame; destroyed with the last reference, which is when wgpu is done
/// with the texture and the frame has waited for its own submission.
pub(super) struct Allocation {
    pub context: Arc<Context>,
    pub image: vk::Image,
    memory: vk::DeviceMemory,
    pub semaphore: Option<vk::Semaphore>,
    pub memory_fd: Option<OwnedFd>,
    pub semaphore_fd: Option<OwnedFd>,
    pub memory_type: u32,
    pub size: u64,
}

impl Allocation {
    /// An image of the size and the format of `config`, in memory of its own that is exported.
    pub fn new(context: &Arc<Context>, config: &Config) -> Result<Self, Error> {
        let mut made = Self {
            context: context.clone(),
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            semaphore: None,
            memory_fd: None,
            semaphore_fd: None,
            memory_type: 0,
            size: 0,
        };

        // Whatever of this fails, `made` destroys what exists of it as it drops.
        made.make_image(config)?;
        made.make_memory()?;
        made.export()?;

        Ok(made)
    }

    fn make_image(&mut self, config: &Config) -> Result<(), Error> {
        let context = &self.context;
        let (unorm, srgb) = formats(config.format);
        let views = [unorm, srgb];
        let mut external = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let mut list = vk::ImageFormatListCreateInfo::default().view_formats(&views);
        let mut info = vk::ImageCreateInfo::default()
            .flags(vk::ImageCreateFlags::MUTABLE_FORMAT)
            .image_type(vk::ImageType::TYPE_2D)
            .format(unorm)
            .extent(vk::Extent3D {
                width: config.width,
                height: config.height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(IMAGE_USAGE)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .push_next(&mut external);

        if context.format_list {
            info = info.push_next(&mut list);
        }

        // SAFETY: the info is made of values that live until the call returns.
        self.image = unsafe { context.raw.create_image(&info, None) }.map_err(Error::device)?;

        Ok(())
    }

    /// Dedicated memory for the image, of a type that it takes (the one on the device first), that
    /// can be exported.
    fn make_memory(&mut self) -> Result<(), Error> {
        let context = &self.context;
        // SAFETY: the image is of this device.
        let needs = unsafe { context.raw.get_image_memory_requirements(self.image) };
        let types = context.memory.memory_types_as_slice();
        let allowed = |index: &usize| needs.memory_type_bits & (1 << *index) != 0;
        let local = |index: &usize| {
            types[*index]
                .property_flags
                .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        };
        let index = (0..types.len())
            .filter(allowed)
            .find(local)
            .or_else(|| (0..types.len()).find(allowed))
            .ok_or(Error::Allocation)?;

        self.memory_type = index as u32;
        self.size = needs.size;

        let mut export = vk::ExportMemoryAllocateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(self.image);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(self.memory_type)
            .push_next(&mut export)
            .push_next(&mut dedicated);

        // SAFETY: the info lives until the call returns; the memory is of a type the image takes.
        self.memory =
            unsafe { context.raw.allocate_memory(&info, None) }.map_err(|_| Error::Allocation)?;

        // SAFETY: the memory is new and as large as the image needs.
        unsafe { context.raw.bind_image_memory(self.image, self.memory, 0) }.map_err(Error::device)
    }

    /// The descriptors of the memory and, where the device has them, of the semaphore.
    fn export(&mut self) -> Result<(), Error> {
        let context = &self.context;
        let memory = vk::MemoryGetFdInfoKHR::default()
            .memory(self.memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);

        // SAFETY: the memory was allocated to be exported as a descriptor of this type.
        let fd = unsafe { context.memory_fd.get_memory_fd(&memory) }.map_err(Error::device)?;

        // SAFETY: the descriptor is new, and is ours.
        self.memory_fd = Some(unsafe { OwnedFd::from_raw_fd(fd) });

        let Some(functions) = &context.semaphore_fd else {
            return Ok(());
        };
        let mut export = vk::ExportSemaphoreCreateInfo::default()
            .handle_types(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut export);

        // SAFETY: the info lives until the call returns.
        let semaphore =
            unsafe { context.raw.create_semaphore(&info, None) }.map_err(Error::device)?;

        self.semaphore = Some(semaphore);

        let get = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(semaphore)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);

        // SAFETY: the semaphore was made to be exported as a descriptor of this type.
        let fd = unsafe { functions.get_semaphore_fd(&get) }.map_err(Error::device)?;

        // SAFETY: the descriptor is new, and is ours.
        self.semaphore_fd = Some(unsafe { OwnedFd::from_raw_fd(fd) });

        Ok(())
    }

    pub fn memory_fd(&self) -> i32 {
        self.memory_fd.as_ref().map_or(-1, |fd| fd.as_raw_fd())
    }

    pub fn semaphore_fd(&self) -> Option<i32> {
        self.semaphore_fd.as_ref().map(|fd| fd.as_raw_fd())
    }
}

impl Drop for Allocation {
    fn drop(&mut self) {
        let raw = &self.context.raw;

        // SAFETY: the handles are this device's; nothing of the GPU uses them any more, which is what
        // a frame waits for before it lets go of its reference (and leaks it when it cannot).
        unsafe {
            if let Some(semaphore) = self.semaphore {
                raw.destroy_semaphore(semaphore, None);
            }

            if self.image != vk::Image::null() {
                raw.destroy_image(self.image, None);
            }

            if self.memory != vk::DeviceMemory::null() {
                raw.free_memory(self.memory, None);
            }
        }
    }
}
