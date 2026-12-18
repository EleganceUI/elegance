//! The barrier that hands an image over to the renderer: ownership goes to the external queue
//! family, in the layout that the renderer's acquire expects.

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
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("gpu image handover"),
    });
    let record = |hal: Option<&mut wgpu::hal::vulkan::CommandEncoder>| {
        // SAFETY: the handle is of the command buffer that is recording, and is not destroyed.
        let commands = unsafe { hal?.raw_handle() };

        record(raw, commands, family, image);

        Some(())
    };

    // SAFETY: the encoder is new and used by nothing else while its command buffer is recorded on,
    // and that buffer is neither ended nor destroyed here.
    unsafe { encoder.as_hal_mut::<Hal, _, _>(record) }?;

    Some(encoder.finish())
}

fn record(raw: &ash::Device, commands: vk::CommandBuffer, family: u32, image: vk::Image) {
    let everything = vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE;
    let range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1);
    let barrier = vk::ImageMemoryBarrier::default()
        .src_queue_family_index(family)
        .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
        .old_layout(HANDOVER)
        .new_layout(HANDOVER)
        .src_access_mask(everything)
        .dst_access_mask(vk::AccessFlags::empty())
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
