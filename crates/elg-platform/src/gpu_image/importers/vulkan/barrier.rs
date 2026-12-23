//! The barriers that move an image between the queue family of the producer and ours, recorded on
//! the command buffer of a wgpu encoder and submitted on its queue.

use super::{Gpu, Hal};
use ash::vk;

const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

/// The queue family and layout an image moves between, and what the move makes visible.
struct Move {
    from_family: u32,
    to_family: u32,
    from: vk::ImageLayout,
    to: vk::ImageLayout,
    src_access: vk::AccessFlags,
    dst_access: vk::AccessFlags,
}

fn barrier(image: vk::Image, step: &Move) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_queue_family_index(step.from_family)
        .dst_queue_family_index(step.to_family)
        .old_layout(step.from)
        .new_layout(step.to)
        .src_access_mask(step.src_access)
        .dst_access_mask(step.dst_access)
        .image(image)
        .subresource_range(COLOR)
}

/// Records one barrier, between all the work before it and all the work after it.
///
/// # Safety
///
/// `commands` is recording, on a device that `raw` is of, and `image` is an image of it.
unsafe fn record(raw: &ash::Device, commands: vk::CommandBuffer, image: vk::Image, step: &Move) {
    let barriers = [barrier(image, step)];
    let stages = vk::PipelineStageFlags::ALL_COMMANDS;

    // SAFETY: as the caller says.
    unsafe {
        raw.cmd_pipeline_barrier(
            commands,
            stages,
            stages,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &barriers,
        );
    }
}

/// The barriers that take the ownership that the producer released (from `from` to `to`) and leave
/// the image in the layout that is sampled in.
pub(super) fn record_acquire(
    raw: &ash::Device,
    commands: vk::CommandBuffer,
    image: vk::Image,
    family: u32,
    from: vk::ImageLayout,
    to: vk::ImageLayout,
) {
    let readable = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
    let everything = vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE;
    let take = Move {
        from_family: vk::QUEUE_FAMILY_EXTERNAL,
        to_family: family,
        from,
        to,
        src_access: vk::AccessFlags::empty(),
        dst_access: everything,
    };

    // SAFETY: the callers record on the command buffer of an encoder, for the image of this device.
    unsafe { record(raw, commands, image, &take) };

    if to != readable {
        let change = Move {
            from_family: family,
            to_family: family,
            from: to,
            to: readable,
            src_access: everything,
            dst_access: vk::AccessFlags::SHADER_READ,
        };

        // SAFETY: as above.
        unsafe { record(raw, commands, image, &change) };
    }
}

/// The barrier that gives the ownership of an image that was sampled back to the producer, in
/// `layout`.
pub(super) fn record_release(
    raw: &ash::Device,
    commands: vk::CommandBuffer,
    image: vk::Image,
    family: u32,
    layout: vk::ImageLayout,
) {
    let give = Move {
        from_family: family,
        to_family: vk::QUEUE_FAMILY_EXTERNAL,
        from: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        to: layout,
        src_access: vk::AccessFlags::SHADER_READ,
        dst_access: vk::AccessFlags::empty(),
    };

    // SAFETY: the callers record on the command buffer of an encoder, for the image of this device.
    unsafe { record(raw, commands, image, &give) };
}

/// Records what `record` does on a command buffer of a new encoder, and submits it, after
/// `wait` is signalled if there is one. None when the command buffer could not be had or submitted.
///
/// The wait is staged on the queue for the next submission, which is this one unless another thread
/// submits first: that submission is earlier in the chain of the queue, so this one still comes
/// after the signal.
pub(super) fn submit(
    gpu: &Gpu,
    wait: Option<vk::Semaphore>,
    record: impl FnOnce(&ash::Device, vk::CommandBuffer),
) -> Option<wgpu::SubmissionIndex> {
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gpu image ownership"),
        });

    let record_on = |hal: Option<&mut wgpu::hal::vulkan::CommandEncoder>| {
        // SAFETY: the handle is of the command buffer that is recording, and is not destroyed.
        let commands = unsafe { hal?.raw_handle() };

        record(&gpu.raw, commands);

        Some(())
    };

    // SAFETY: the encoder is new and used by nothing else while its command buffer is recorded on,
    // and that buffer is neither ended nor destroyed here.
    let recorded = unsafe { encoder.as_hal_mut::<Hal, _, _>(record_on) };

    recorded?;

    let finished = encoder.finish();

    let _guard = gpu.queue_lock.lock().unwrap_or_else(|e| e.into_inner());

    if let Some(semaphore) = wait {
        // SAFETY: the queue is only read, while the guard is held, which is dropped before the
        // submission.
        let queue = unsafe { gpu.queue.as_hal::<Hal>() }?;

        queue.add_wait_semaphore(semaphore, None, vk::PipelineStageFlags::ALL_COMMANDS);
    }

    gpu.queue.submit([finished])
}
