//! Frames that a producer made on a Vulkan device of its own are imported into the device of the
//! renderer, drawn with their own pixels, and given back once. The producer here is a second
//! `VkDevice` on the physical device that wgpu opened, which exports an opaque file descriptor.

#![cfg(target_os = "linux")]

use ash::vk;
use elg_geometry::{Rect, Size};
use elg_media::{GpuImage, GpuImageFrame, GpuImageSender};
use elg_paint::Color;
use elg_platform::gpu_image::{VulkanOpaqueFd, VulkanRelease, backend};
use elg_render::display::{
    Command, ContentMode, GpuImageError, GpuImageFormat, GpuImageOrigin, NativeFrame,
    ReleaseStatus, Scene, VideoCommand, set_importer,
};
use elg_render::gpu::{
    GpuContext, GpuOptions, Renderer, Target, announce_importer, set_external_backend,
};
use std::any::Any;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

type Hal = wgpu::hal::api::Vulkan;

const WIDTH: u32 = 8;
const HEIGHT: u32 = 4;

/// The importer of the process and its backend are shared by the tests of this file.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Puts the process back as it was when the test ends, even when it fails.
struct Reset(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Drop for Reset {
    fn drop(&mut self) {
        set_importer(None);
        set_external_backend(None);
    }
}

/// A context on a Vulkan adapter, with the importer of the platform announced for it. None when
/// the machine has no adapter, or one that is not Vulkan, unless the test is required to run.
fn start() -> Option<(GpuContext, Reset)> {
    let lock = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let required = std::env::var("ELG_GPU_REQUIRED").is_ok();

    // Before the context: the backend opens the device, with the extension for semaphores.
    let reset = Reset(lock);

    set_external_backend(backend());

    let context = match GpuContext::new(GpuOptions::from_env()) {
        Ok(context) => context,
        Err(error) => {
            assert!(
                !required,
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");

            return None;
        }
    };

    let info = context.info();

    eprintln!("adapter: {} ({:?})", info.name, info.backend);

    if info.backend != wgpu::Backend::Vulkan {
        assert!(
            !required,
            "the adapter is not a Vulkan one, and ELG_GPU_REQUIRED is set"
        );
        eprintln!("skipping: the adapter is not a Vulkan one");

        return None;
    }

    assert!(announce_importer(&context).is_some());

    Some((context, reset))
}

/// A device of the producer, on the physical device of the renderer's.
struct Producer {
    instance: ash::Instance,
    raw: ash::Device,
    queue: vk::Queue,
    family: u32,
    memory: vk::PhysicalDeviceMemoryProperties,
    /// Whether it can hold its work back until the test opens a gate, and signal a semaphore that
    /// it exports.
    signals: bool,
}

impl Producer {
    fn new(context: &GpuContext) -> Self {
        // SAFETY: the device is only read, while the guard is held.
        let hal = unsafe { context.device.as_hal::<Hal>() }.expect("a Vulkan device");
        let instance = hal.shared_instance().raw_instance().clone();
        let physical = hal.raw_physical_device();
        let family = hal.queue_family_index();

        let wanted = [
            ash::khr::external_memory::NAME,
            ash::khr::external_memory_fd::NAME,
            ash::khr::dedicated_allocation::NAME,
            ash::khr::get_memory_requirements2::NAME,
            ash::khr::external_semaphore::NAME,
            ash::khr::external_semaphore_fd::NAME,
        ];
        // SAFETY: the physical device is the renderer's, of the instance that is held.
        let offered = unsafe { instance.enumerate_device_extension_properties(physical) }
            .expect("the extensions of the device");
        let names: Vec<_> = wanted
            .iter()
            .filter(|name| {
                offered
                    .iter()
                    .any(|offer| offer.extension_name_as_c_str() == Ok(**name))
            })
            .map(|name| name.as_ptr())
            .collect();

        let priorities = [1.0];
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&priorities)];
        // Waiting for a semaphore of a count, which keeps the producer's work from starting until the
        // test says so, needs the feature of Vulkan 1.2 that a device may not have.
        let mut timeline = vk::PhysicalDeviceTimelineSemaphoreFeatures::default();
        let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut timeline);

        // SAFETY: the physical device is the renderer's, of the instance that is held.
        unsafe { instance.get_physical_device_features2(physical, &mut features) };

        let timeline_offered = timeline.timeline_semaphore == vk::TRUE;
        let signals = timeline_offered
            && [
                ash::khr::external_semaphore::NAME,
                ash::khr::external_semaphore_fd::NAME,
            ]
            .iter()
            .all(|name| {
                offered
                    .iter()
                    .any(|offer| offer.extension_name_as_c_str() == Ok(*name))
            });
        let mut enabled = vk::PhysicalDeviceTimelineSemaphoreFeatures::default()
            .timeline_semaphore(timeline_offered);
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&names)
            .push_next(&mut enabled);

        // SAFETY: the info points to what lives until the call returns, on the renderer's physical device.
        let raw = unsafe { instance.create_device(physical, &info, None) }.expect("a device");
        // SAFETY: the queue was asked for with the device.
        let queue = unsafe { raw.get_device_queue(family, 0) };
        // SAFETY: as above.
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };

        Self {
            instance,
            raw,
            queue,
            family,
            memory,
            signals,
        }
    }

    /// The memory type of `bits` that has `wanted`, or the first one there is.
    fn memory_type(&self, bits: u32, wanted: vk::MemoryPropertyFlags) -> u32 {
        let types = &self.memory.memory_types[..self.memory.memory_type_count as usize];
        let allowed = |index: &usize| bits & (1 << *index) != 0;
        let has = |index: &usize| types[*index].property_flags.contains(wanted);

        let found = (0..types.len())
            .filter(allowed)
            .find(has)
            .or_else(|| (0..types.len()).find(allowed));

        found.expect("a memory type") as u32
    }

    /// An image of the pixels, in memory that is exported, and released to the external queue
    /// family: what a producer hands over.
    fn export(&self, pixels: &[u8]) -> Exported {
        let (image, memory, size, type_index) = self.exported_image();

        self.fill(image, pixels);

        let fd = ash::khr::external_memory_fd::Device::new(&self.instance, &self.raw);
        let info = vk::MemoryGetFdInfoKHR::default()
            .memory(memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        // SAFETY: the memory was allocated to be exported as a descriptor of this type.
        let fd = unsafe { fd.get_memory_fd(&info) }.expect("a file descriptor");

        Exported {
            raw: self.raw.clone(),
            image,
            memory,
            // SAFETY: the descriptor is new, and is the test's own.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            size,
            memory_type_index: type_index,
        }
    }

    /// An image made the way the importer makes its own, with dedicated memory that can be exported.
    fn exported_image(&self) -> (vk::Image, vk::DeviceMemory, u64, u32) {
        let views = [vk::Format::R8G8B8A8_UNORM, vk::Format::R8G8B8A8_SRGB];
        let mut external = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let mut list = vk::ImageFormatListCreateInfo::default().view_formats(&views);
        let info = vk::ImageCreateInfo::default()
            .flags(vk::ImageCreateFlags::MUTABLE_FORMAT)
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R8G8B8A8_UNORM)
            .extent(vk::Extent3D {
                width: WIDTH,
                height: HEIGHT,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .push_next(&mut external)
            .push_next(&mut list);

        // SAFETY: the infos live until the calls return.
        let image = unsafe { self.raw.create_image(&info, None) }.expect("an image");
        // SAFETY: the image is of this device.
        let needs = unsafe { self.raw.get_image_memory_requirements(image) };
        let type_index = self.memory_type(
            needs.memory_type_bits,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        );

        let mut export = vk::ExportMemoryAllocateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let allocation = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(type_index)
            .push_next(&mut export)
            .push_next(&mut dedicated);

        // SAFETY: the infos live until the calls return, and the memory is of a type the image takes.
        let memory = unsafe { self.raw.allocate_memory(&allocation, None) }.expect("memory");
        // SAFETY: the memory is new, and is as large as the image needs.
        unsafe { self.raw.bind_image_memory(image, memory, 0) }.expect("bound memory");

        (image, memory, needs.size, type_index)
    }

    /// Copies `pixels` into the image, and releases it to the external queue family, from the layout
    /// of a copy to the one that is sampled in. Returns when that is done.
    fn fill(&self, image: vk::Image, pixels: &[u8]) {
        let (buffer, memory) = self.staging(pixels);
        let pool_info = vk::CommandPoolCreateInfo::default().queue_family_index(self.family);
        // SAFETY: the infos live until the calls return; everything made here is destroyed below.
        let pool = unsafe { self.raw.create_command_pool(&pool_info, None) }.expect("a pool");
        let allocate = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .command_buffer_count(1);
        // SAFETY: as above.
        let commands =
            unsafe { self.raw.allocate_command_buffers(&allocate) }.expect("commands")[0];

        self.record(commands, image, buffer);

        let buffers = [commands];
        let submit = vk::SubmitInfo::default().command_buffers(&buffers);

        // SAFETY: the commands are recorded, and everything they use lives until the queue is idle.
        unsafe {
            self.raw
                .queue_submit(self.queue, &[submit], vk::Fence::null())
                .expect("a submission");
            self.raw
                .queue_wait_idle(self.queue)
                .expect("the producer's writes");
            self.raw.destroy_command_pool(pool, None);
            self.raw.destroy_buffer(buffer, None);
            self.raw.free_memory(memory, None);
        }
    }

    fn record(&self, commands: vk::CommandBuffer, image: vk::Image, buffer: vk::Buffer) {
        let color = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let barrier = |from, to, source, target, access, destination| {
            vk::ImageMemoryBarrier::default()
                .old_layout(from)
                .new_layout(to)
                .src_queue_family_index(source)
                .dst_queue_family_index(target)
                .src_access_mask(access)
                .dst_access_mask(destination)
                .image(image)
                .subresource_range(color)
        };
        let ignored = vk::QUEUE_FAMILY_IGNORED;
        let begin = [barrier(
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            ignored,
            ignored,
            vk::AccessFlags::empty(),
            vk::AccessFlags::TRANSFER_WRITE,
        )];
        let release = [barrier(
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            self.family,
            vk::QUEUE_FAMILY_EXTERNAL,
            vk::AccessFlags::TRANSFER_WRITE,
            vk::AccessFlags::empty(),
        )];
        let region = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .image_extent(vk::Extent3D {
                width: WIDTH,
                height: HEIGHT,
                depth: 1,
            });
        let all = vk::PipelineStageFlags::ALL_COMMANDS;
        let nothing = vk::DependencyFlags::empty();

        // SAFETY: the commands are new, and the image and the buffer are of this device.
        unsafe {
            let begin_info = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);

            self.raw
                .begin_command_buffer(commands, &begin_info)
                .expect("recording");
            self.raw
                .cmd_pipeline_barrier(commands, all, all, nothing, &[], &[], &begin);
            self.raw.cmd_copy_buffer_to_image(
                commands,
                buffer,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            self.raw
                .cmd_pipeline_barrier(commands, all, all, nothing, &[], &[], &release);
            self.raw
                .end_command_buffer(commands)
                .expect("recorded commands");
        }
    }

    /// A buffer that holds `pixels`, in memory that the host wrote.
    fn staging(&self, pixels: &[u8]) -> (vk::Buffer, vk::DeviceMemory) {
        let info = vk::BufferCreateInfo::default()
            .size(pixels.len() as u64)
            .usage(vk::BufferUsageFlags::TRANSFER_SRC)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: the info lives until the call returns.
        let buffer = unsafe { self.raw.create_buffer(&info, None) }.expect("a buffer");
        // SAFETY: the buffer is of this device.
        let needs = unsafe { self.raw.get_buffer_memory_requirements(buffer) };
        let wanted = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let allocation = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(self.memory_type(needs.memory_type_bits, wanted));

        // SAFETY: the memory is of a type that the host can map, as large as the buffer needs, and
        // is mapped for the length of the pixels only.
        unsafe {
            let memory = self.raw.allocate_memory(&allocation, None).expect("memory");
            self.raw
                .bind_buffer_memory(buffer, memory, 0)
                .expect("bound memory");

            let mapped = self
                .raw
                .map_memory(memory, 0, pixels.len() as u64, vk::MemoryMapFlags::empty())
                .expect("mapped memory");

            std::ptr::copy_nonoverlapping(pixels.as_ptr(), mapped.cast::<u8>(), pixels.len());
            self.raw.unmap_memory(memory);

            (buffer, memory)
        }
    }
}

impl Drop for Producer {
    fn drop(&mut self) {
        // SAFETY: every image of the device is gone, as the tests drop them first.
        unsafe {
            let _ = self.raw.device_wait_idle();

            self.raw.destroy_device(None);
        }
    }
}

/// An image of the producer, with the descriptor of its memory, which the producer keeps.
struct Exported {
    raw: ash::Device,
    image: vk::Image,
    memory: vk::DeviceMemory,
    fd: OwnedFd,
    size: u64,
    memory_type_index: u32,
}

impl Exported {
    /// What the producer says of the image, as the contract has it.
    fn payload(&self) -> VulkanOpaqueFd {
        VulkanOpaqueFd {
            memory_fd: self.fd.as_raw_fd(),
            image_flags: vk::ImageCreateFlags::MUTABLE_FORMAT.as_raw(),
            image_usage: (vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
                .as_raw(),
            image_tiling: vk::ImageTiling::OPTIMAL.as_raw(),
            external_handle_types: vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD.as_raw(),
            memory_type_index: self.memory_type_index,
            allocation_size: self.size,
            dedicated_allocation: true,
            old_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL.as_raw(),
            new_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL.as_raw(),
            producer_fence_fd: None,
        }
    }
}

impl Drop for Exported {
    fn drop(&mut self) {
        // SAFETY: the renderer gave the image back, or never had it, before the test drops this.
        unsafe {
            self.raw.destroy_image(self.image, None);
            self.raw.free_memory(self.memory, None);
        }
    }
}

/// What the producers were told: the status, the token and what Vulkan added.
type Released = Arc<Mutex<Vec<(ReleaseStatus, u64, Option<VulkanRelease>)>>>;

fn told(released: &Released) -> Vec<(ReleaseStatus, u64, Option<VulkanRelease>)> {
    released.lock().unwrap().clone()
}

fn frame(payload: VulkanOpaqueFd, token: u64, released: &Released) -> GpuImageFrame {
    let noted = released.clone();
    let release = Box::new(move |release: &elg_render::display::GpuImageRelease<'_>| {
        let vulkan = VulkanRelease::of(release).cloned();

        noted
            .lock()
            .unwrap()
            .push((release.status, release.token, vulkan));
    });

    // SAFETY: the payload describes an image that the test made, and does not write it again until
    // the release.
    unsafe { payload.into_frame(GpuImageFormat::Rgba8, WIDTH, HEIGHT, token, release) }
}

/// A pixel of the picture: every one has colours of its own, so that a flip or a swap is seen, and
/// `shift` makes another picture of it.
fn pixel(x: u32, y: u32, shift: u8) -> [u8; 4] {
    [
        (30 + 25 * x) as u8 + shift,
        (40 + 50 * y) as u8 + shift,
        (200 - 10 * (x + y)) as u8 + shift,
        255,
    ]
}

fn picture(shift: u8) -> Vec<u8> {
    let rows = 0..HEIGHT;

    rows.flat_map(|y| (0..WIDTH).flat_map(move |x| pixel(x, y, shift)))
        .collect()
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);

    while !done() {
        assert!(Instant::now() < limit, "timed out waiting for {what}");

        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The image drawn the way a view draws it, and read back.
fn drawn(context: &GpuContext, image: &GpuImage) -> Vec<u8> {
    let source = image.source();
    let video = VideoCommand {
        rect: Rect::new(0.0, 0.0, WIDTH as f32, HEIGHT as f32),
        uv: Rect::new(0.0, 0.0, 1.0, 1.0),
        frame_version: source.version(),
        source,
        opacity: 1.0,
        content_mode: Some(ContentMode::Fill),
    };
    let scene = Scene {
        size: Size::new(WIDTH as f32, HEIGHT as f32),
        scale: 1.0,
        background: Color::BLACK,
        commands: vec![Command::Video(video)],
    };
    let target = Target::offscreen(context, WIDTH, HEIGHT);
    let report = Renderer::new().render(context, &scene, &target);

    assert_eq!(report.unsupported, 0);

    target.read_pixels(context)
}

fn assert_picture(pixels: &[u8], shift: u8) {
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let at = ((y * WIDTH + x) * 4) as usize;
            let want = pixel(x, y, shift);
            let got = &pixels[at..at + 4];

            assert!(
                got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2),
                "pixel ({x}, {y}) is {got:?}, and should be {want:?}"
            );
        }
    }
}

fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd").map_or(0, |fds| fds.count())
}

fn handed_back(sender: &GpuImageSender, frame: GpuImageFrame) -> (GpuImageError, GpuImageFrame) {
    match sender.publish(frame) {
        Ok(()) => panic!("the frame was accepted"),
        Err(error) => error,
    }
}

#[test]
fn a_frame_from_another_vulkan_device_is_drawn_with_its_pixels_and_given_back_once() {
    let Some((context, _reset)) = start() else {
        return;
    };
    let producer = Producer::new(&context);
    let released = Released::default();
    let image = GpuImage::new(WIDTH, HEIGHT, GpuImageOrigin::TopLeft).unwrap();
    let sender = image.sender();

    let first = producer.export(&picture(0));
    let accepted = sender.publish(frame(first.payload(), 1, &released));

    assert!(
        accepted.is_ok(),
        "{:?}",
        accepted.err().map(|(error, _)| error)
    );
    assert_picture(&drawn(&context, &image), 0);

    // Shown and drawn: not given back.
    assert!(told(&released).is_empty());

    // Another frame in its place: the first is given back, once, with what the producer needs to
    // take its image again.
    let second = producer.export(&picture(5));

    assert!(
        sender
            .publish(frame(second.payload(), 2, &released))
            .is_ok()
    );

    wait_for("the release of the first frame", || {
        told(&released).len() == 1
    });

    let readable = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL.as_raw();
    let back = VulkanRelease {
        fence_fd: None,
        old_layout: readable,
        new_layout: readable,
    };

    assert_eq!(
        told(&released),
        [(ReleaseStatus::Ok, 1, Some(back.clone()))]
    );

    // The second is the one drawn now.
    assert_picture(&drawn(&context, &image), 5);

    sender.clear();

    wait_for("the release of the second frame", || {
        told(&released).len() == 2
    });

    // A frame that is shown when the picture and what publishes into it end is given back too.
    let third = producer.export(&picture(9));

    assert!(sender.publish(frame(third.payload(), 3, &released)).is_ok());
    assert_picture(&drawn(&context, &image), 9);

    drop(image);
    drop(sender);

    wait_for("the release of the third frame", || {
        told(&released).len() == 3
    });

    // No frame is given back twice.
    std::thread::sleep(Duration::from_millis(100));

    let tokens: Vec<u64> = told(&released).iter().map(|(_, token, _)| *token).collect();

    assert_eq!(tokens, [1, 2, 3]);
    assert!(
        told(&released)
            .iter()
            .all(|entry| entry.0 == ReleaseStatus::Ok && entry.2 == Some(back.clone()))
    );
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    // Only the producer's own images are left to destroy, with the device they are of.
    drop(first);
    drop(second);
    drop(third);
    drop(producer);
}

#[derive(Debug)]
struct OtherPayload;

impl NativeFrame for OtherPayload {
    fn validate(&self) -> Result<(), GpuImageError> {
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[test]
fn a_frame_that_cannot_be_imported_is_given_back_with_the_reason_and_is_never_released() {
    let Some((context, _reset)) = start() else {
        return;
    };
    let producer = Producer::new(&context);
    let released = Released::default();
    let image = GpuImage::new(WIDTH, HEIGHT, GpuImageOrigin::TopLeft).unwrap();
    let sender = image.sender();
    let exported = producer.export(&picture(0));
    let good = exported.payload();

    let wrong = [
        (
            "memory smaller than the image needs",
            VulkanOpaqueFd {
                allocation_size: exported.size / 2,
                ..good.clone()
            },
            GpuImageError::InvalidArgument,
        ),
        (
            "usage that cannot be sampled",
            VulkanOpaqueFd {
                image_usage: vk::ImageUsageFlags::TRANSFER_DST.as_raw(),
                ..good.clone()
            },
            GpuImageError::InvalidArgument,
        ),
        (
            "a descriptor that is not one",
            VulkanOpaqueFd {
                memory_fd: -1,
                ..good.clone()
            },
            GpuImageError::InvalidArgument,
        ),
        (
            "a memory type that the device does not have",
            VulkanOpaqueFd {
                memory_type_index: 31,
                ..good.clone()
            },
            GpuImageError::InvalidArgument,
        ),
        (
            // Not a semaphore: refused where semaphores are imported, and not imported at all
            // where the device cannot.
            "a descriptor that is not a semaphore",
            VulkanOpaqueFd {
                producer_fence_fd: Some(good.memory_fd),
                ..good.clone()
            },
            if imports_semaphores(&context) {
                GpuImageError::ImportFailed
            } else {
                GpuImageError::Unsupported
            },
        ),
    ];

    let before = open_fds();

    for (what, payload, error) in wrong {
        let (refused, handed) = handed_back(&sender, frame(payload, 7, &released));

        assert_eq!(refused, error, "{what}");
        assert_eq!(handed.token, 7, "{what}");
    }

    // A picture too large for the device is refused before anything is made.
    let mut large = frame(good.clone(), 8, &released);

    large.width = u32::MAX;

    assert_eq!(
        handed_back(&sender, large).0,
        GpuImageError::InvalidArgument,
        "a picture larger than the device takes"
    );

    // A payload of another platform is not one this importer knows.
    let other = GpuImageFrame {
        native: Box::new(OtherPayload),
        ..frame(good.clone(), 9, &released)
    };

    assert_eq!(handed_back(&sender, other).0, GpuImageError::Unsupported);

    // What was refused kept no descriptor, and called no release.
    assert_eq!(open_fds(), before);
    assert!(told(&released).is_empty());
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    // The importer works after all of that.
    assert!(sender.publish(frame(good, 10, &released)).is_ok());
    assert_picture(&drawn(&context, &image), 0);

    sender.clear();

    wait_for("the release of the frame", || told(&released).len() == 1);

    assert_eq!(told(&released)[0].1, 10);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    drop(exported);
    drop(producer);
}

#[test]
fn a_descriptor_that_is_not_memory_is_refused_and_the_process_goes_on() {
    let Some((context, _reset)) = start() else {
        return;
    };
    let producer = Producer::new(&context);
    let released = Released::default();
    let image = GpuImage::new(WIDTH, HEIGHT, GpuImageOrigin::TopLeft).unwrap();
    let sender = image.sender();
    let exported = producer.export(&picture(0));
    // A file that is open, and is not the memory of any image: some drivers close it as they refuse
    // it, and the importer must not close it again.
    let file = std::fs::File::open("/dev/null").expect("a file");
    let payload = VulkanOpaqueFd {
        memory_fd: file.as_raw_fd(),
        ..exported.payload()
    };

    for _ in 0..3 {
        let (refused, handed) = handed_back(&sender, frame(payload.clone(), 5, &released));

        assert_eq!(refused, GpuImageError::ImportFailed);
        assert_eq!(handed.token, 5);
    }

    assert!(told(&released).is_empty());

    // The importer works after that.
    assert!(
        sender
            .publish(frame(exported.payload(), 6, &released))
            .is_ok()
    );
    assert_picture(&drawn(&context, &image), 0);

    sender.clear();

    wait_for("the release of the frame", || told(&released).len() == 1);

    drop(exported);
    drop(producer);
    // The file is still open: it was ours.
    drop(file);
}

/// The extension that lets a device of the renderer import the semaphore of a producer, as the
/// importer enabled it.
fn imports_semaphores(context: &GpuContext) -> bool {
    // SAFETY: the device is only read, while the guard is held.
    let hal = unsafe { context.device.as_hal::<Hal>() }.expect("a Vulkan device");

    hal.enabled_device_extensions()
        .contains(&ash::khr::external_semaphore_fd::NAME)
}

/// What holds a producer's work back until it is opened, and the memory of that work.
struct Gate {
    raw: ash::Device,
    /// A semaphore of a count, which the work waits to reach 1.
    gate: vk::Semaphore,
    /// The binary semaphore that the work signals, and that is exported.
    done: vk::Semaphore,
    pool: vk::CommandPool,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
}

impl Gate {
    fn open(&self) {
        let info = vk::SemaphoreSignalInfo::default()
            .semaphore(self.gate)
            .value(1);

        // SAFETY: the semaphore is of this device, and 1 is above its count.
        unsafe { self.raw.signal_semaphore(&info) }.expect("the gate opens");
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        // A gate that nobody opened is opened, so that a test that fails does not wait for ever.
        self.open();

        // SAFETY: the work is finished before what it uses is destroyed.
        unsafe {
            let _ = self.raw.device_wait_idle();

            self.raw.destroy_command_pool(self.pool, None);
            self.raw.destroy_buffer(self.buffer, None);
            self.raw.free_memory(self.memory, None);
            self.raw.destroy_semaphore(self.gate, None);
            self.raw.destroy_semaphore(self.done, None);
        }
    }
}

impl Producer {
    /// Like `export`, but the work that fills the image waits for the gate, and signals a semaphore
    /// that is exported as a descriptor. Returns when the work is submitted, which is not when it
    /// is done.
    fn export_gated(&self, pixels: &[u8]) -> (Exported, OwnedFd, Gate) {
        let (image, memory, size, type_index) = self.exported_image();
        let (buffer, staging) = self.staging(pixels);

        let mut kind = vk::SemaphoreTypeCreateInfo::default()
            .semaphore_type(vk::SemaphoreType::TIMELINE)
            .initial_value(0);
        let gate_info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        let mut export = vk::ExportSemaphoreCreateInfo::default()
            .handle_types(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
        let done_info = vk::SemaphoreCreateInfo::default().push_next(&mut export);

        // SAFETY: the infos live until the calls return.
        let (gate, done) = unsafe {
            (
                self.raw.create_semaphore(&gate_info, None).expect("a gate"),
                self.raw
                    .create_semaphore(&done_info, None)
                    .expect("a semaphore to signal"),
            )
        };

        let pool_info = vk::CommandPoolCreateInfo::default().queue_family_index(self.family);
        // SAFETY: the infos live until the calls return; the gate destroys what is made here.
        let pool = unsafe { self.raw.create_command_pool(&pool_info, None) }.expect("a pool");
        let allocate = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .command_buffer_count(1);
        // SAFETY: as above.
        let commands =
            unsafe { self.raw.allocate_command_buffers(&allocate) }.expect("commands")[0];

        self.record(commands, image, buffer);

        let buffers = [commands];
        let waits = [gate];
        let signals = [done];
        let stages = [vk::PipelineStageFlags::TOP_OF_PIPE];
        let wait_values = [1_u64];
        let signal_values = [0_u64];
        let mut values = vk::TimelineSemaphoreSubmitInfo::default()
            .wait_semaphore_values(&wait_values)
            .signal_semaphore_values(&signal_values);
        let submit = vk::SubmitInfo::default()
            .command_buffers(&buffers)
            .wait_semaphores(&waits)
            .wait_dst_stage_mask(&stages)
            .signal_semaphores(&signals)
            .push_next(&mut values);

        // SAFETY: the commands are recorded, and what they use lives as long as the gate does.
        unsafe {
            self.raw
                .queue_submit(self.queue, &[submit], vk::Fence::null())
                .expect("a submission");
        }

        let fd_functions = ash::khr::external_semaphore_fd::Device::new(&self.instance, &self.raw);
        let get = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(done)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::OPAQUE_FD);
        // SAFETY: the semaphore was made to be exported as a descriptor of this type.
        let fd = unsafe { fd_functions.get_semaphore_fd(&get) }.expect("a descriptor");

        let memory_fd = ash::khr::external_memory_fd::Device::new(&self.instance, &self.raw);
        let info = vk::MemoryGetFdInfoKHR::default()
            .memory(memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD);
        // SAFETY: the memory was allocated to be exported as a descriptor of this type.
        let memory_fd = unsafe { memory_fd.get_memory_fd(&info) }.expect("a file descriptor");

        (
            Exported {
                raw: self.raw.clone(),
                image,
                memory,
                // SAFETY: the descriptor is new, and is the test's own.
                fd: unsafe { OwnedFd::from_raw_fd(memory_fd) },
                size,
                memory_type_index: type_index,
            },
            // SAFETY: as above.
            unsafe { OwnedFd::from_raw_fd(fd) },
            Gate {
                raw: self.raw.clone(),
                gate,
                done,
                pool,
                buffer,
                memory: staging,
            },
        )
    }
}

/// A context and a producer that can hold its work back, or none where the machine cannot.
fn gated() -> Option<(GpuContext, Reset, Producer)> {
    let (context, reset) = start()?;
    let producer = Producer::new(&context);

    if !producer.signals || !imports_semaphores(&context) {
        eprintln!("skipping: semaphores of descriptors are not imported here");

        return None;
    }

    Some((context, reset, producer))
}

#[test]
fn a_frame_waits_for_the_semaphore_of_its_producer_before_it_is_drawn() {
    let Some((context, _reset, producer)) = gated() else {
        return;
    };
    let released = Released::default();
    let image = GpuImage::new(WIDTH, HEIGHT, GpuImageOrigin::TopLeft).unwrap();
    let sender = image.sender();

    let (exported, signal, gate) = producer.export_gated(&picture(0));
    let gate = Arc::new(gate);
    let opening = gate.clone();
    let started = Instant::now();
    let opener = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        opening.open();
    });
    let payload = VulkanOpaqueFd {
        producer_fence_fd: Some(signal.as_raw_fd()),
        ..exported.payload()
    };
    let accepted = sender.publish(frame(payload, 1, &released));

    assert!(
        accepted.is_ok(),
        "{:?}",
        accepted.err().map(|(error, _)| error)
    );
    // The CPU does not wait: the GPU does.
    assert!(started.elapsed() < Duration::from_millis(300));

    // Drawn only after the producer's work was, and with what it wrote.
    let pixels = drawn(&context, &image);

    assert!(started.elapsed() >= Duration::from_millis(350));
    assert_picture(&pixels, 0);

    sender.clear();
    opener.join().unwrap();

    wait_for("the release", || told(&released).len() == 1);

    assert_eq!(told(&released)[0].0, ReleaseStatus::Ok);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    drop(image);
    drop(sender);
    drop(exported);
    drop(gate);
    drop(producer);
}

#[test]
fn a_frame_that_is_dropped_before_it_is_drawn_is_given_back_when_its_producer_signals() {
    let Some((context, _reset, producer)) = gated() else {
        return;
    };
    let released = Released::default();
    let image = GpuImage::new(WIDTH, HEIGHT, GpuImageOrigin::TopLeft).unwrap();
    let sender = image.sender();

    let (exported, signal, gate) = producer.export_gated(&picture(0));
    let payload = VulkanOpaqueFd {
        producer_fence_fd: Some(signal.as_raw_fd()),
        ..exported.payload()
    };

    assert!(sender.publish(frame(payload, 1, &released)).is_ok());

    sender.clear();

    // The GPU still waits for the producer, and the image is not given back before it is done with.
    std::thread::sleep(Duration::from_millis(150));

    assert!(told(&released).is_empty());

    gate.open();

    wait_for("the release", || told(&released).len() == 1);

    assert_eq!(told(&released)[0].0, ReleaseStatus::Ok);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    drop(image);
    drop(sender);
    drop(exported);
    drop(gate);
    drop(producer);
}
