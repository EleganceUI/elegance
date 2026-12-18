//! The barriers of the handover of an image: to the renderer, where ownership goes to the external
//! queue family in the layout that the renderer's acquire expects, and back from it when the image is
//! drawn into again.

use super::{HANDOVER, Hal};
use ash::vk;

/// A command buffer, of an encoder of its own, that releases `image` from `family` to the external
/// queue family. It is submitted after the encoder that drew the image, which leaves the image in the
/// layout this barrier says.
pub(super) fn encoder(
    device: &wgpu::Device,
    raw: &ash::Device,
    family: u32,
    image: vk::Image,
) -> Option<wgpu::CommandBuffer> {
    transfer(device, raw, family, image, Direction::Release)
}

/// The same the other way: ownership of an image that the renderer gave back is taken from the
/// external queue family, before it is drawn into again.
pub(super) fn acquire_encoder(
    device: &wgpu::Device,
    raw: &ash::Device,
    family: u32,
    image: vk::Image,
) -> Option<wgpu::CommandBuffer> {
    transfer(device, raw, family, image, Direction::Acquire)
}

#[derive(Clone, Copy)]
enum Direction {
    Release,
    Acquire,
}

fn transfer(
    device: &wgpu::Device,
    raw: &ash::Device,
    family: u32,
    image: vk::Image,
    direction: Direction,
) -> Option<wgpu::CommandBuffer> {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some(match direction {
            Direction::Release => "gpu image handover",
            Direction::Acquire => "gpu image take back",
        }),
    });
    let record = |hal: Option<&mut wgpu::hal::vulkan::CommandEncoder>| {
        // SAFETY: the handle is of the command buffer that is recording, and is not destroyed.
        let commands = unsafe { hal?.raw_handle() };

        record(raw, commands, family, image, direction);

        Some(())
    };

    // SAFETY: the encoder is new and used by nothing else while its command buffer is recorded on,
    // and that buffer is neither ended nor destroyed here.
    unsafe { encoder.as_hal_mut::<Hal, _, _>(record) }?;

    Some(encoder.finish())
}

fn record(
    raw: &ash::Device,
    commands: vk::CommandBuffer,
    family: u32,
    image: vk::Image,
    direction: Direction,
) {
    let everything = vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE;
    let range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1);
    let (from, to, source, destination) = match direction {
        Direction::Release => (
            family,
            vk::QUEUE_FAMILY_EXTERNAL,
            everything,
            vk::AccessFlags::empty(),
        ),
        Direction::Acquire => (
            vk::QUEUE_FAMILY_EXTERNAL,
            family,
            vk::AccessFlags::empty(),
            everything,
        ),
    };
    let barrier = vk::ImageMemoryBarrier::default()
        .src_queue_family_index(from)
        .dst_queue_family_index(to)
        .old_layout(HANDOVER)
        .new_layout(HANDOVER)
        .src_access_mask(source)
        .dst_access_mask(destination)
        .image(image)
        .subresource_range(range);
    let stages = vk::PipelineStageFlags::ALL_COMMANDS;

    // SAFETY: the command buffer is recording, on the device that `raw` is of, for an image of it.
    unsafe {
        raw.cmd_pipeline_barrier(
            commands,
            stages,
            stages,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[barrier],
        );
    }
}
