//! Internal GPU resource helpers shared across `elg-render` pipelines: growing per-submission
//! vertex staging buffers and bounded texture-view bind group caches.

use crate::gpu::GpuContext;

/// Growing `VERTEX | COPY_DST` buffer written at aligned disjoint offsets across passes in one
/// submission and reset to offset 0 after submission.
#[derive(Default)]
pub(crate) struct StagingVertexBuffer {
    buffer: Option<(wgpu::Buffer, u64)>,
    cursor: u64,
    /// Replaced buffers kept alive until the current submission finishes encoding, then destroyed.
    retired: Vec<wgpu::Buffer>,
}

impl StagingVertexBuffer {
    /// Resets the write cursor so the next submission reuses the buffer from offset 0, and
    /// destroys any smaller buffers replaced during the submitted commands.
    pub(crate) fn end_submission(&mut self) {
        self.cursor = 0;
        for buffer in self.retired.drain(..) {
            buffer.destroy();
        }
    }

    /// Reserves an aligned slice of `len` bytes, growing the backing buffer when needed, and
    /// returns `(buffer, offset)`.
    pub(crate) fn reserve(
        &mut self,
        context: &GpuContext,
        label: &'static str,
        min_capacity: u64,
        len: u64,
    ) -> (wgpu::Buffer, u64) {
        let aligned = len.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        let needs_grow = match &self.buffer {
            Some((_, capacity)) => self.cursor.saturating_add(aligned) > *capacity,
            None => true,
        };

        if needs_grow {
            let current_cap = self.buffer.as_ref().map_or(0, |(_, cap)| *cap);
            let needed = self.cursor.saturating_add(aligned);
            let new_cap = needed
                .max(current_cap.saturating_mul(2))
                .max(min_capacity)
                .next_power_of_two();
            let buffer = context.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: new_cap,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if let Some((old, _)) = self.buffer.replace((buffer, new_cap)) {
                self.retired.push(old);
            }
            self.cursor = 0;
        }

        let offset = self.cursor;
        self.cursor = offset.saturating_add(aligned);
        let buffer = self.buffer.as_ref().expect("created above").0.clone();

        (buffer, offset)
    }

    /// Reserves a disjoint slice and uploads `bytes`, returning `(buffer, offset, len)`.
    pub(crate) fn stage(
        &mut self,
        context: &GpuContext,
        label: &'static str,
        min_capacity: u64,
        bytes: &[u8],
    ) -> (wgpu::Buffer, u64, u64) {
        let len = bytes.len() as u64;
        let (buffer, offset) = self.reserve(context, label, min_capacity, len);

        context.queue.write_buffer(&buffer, offset, bytes);

        (buffer, offset, len)
    }
}

impl Drop for StagingVertexBuffer {
    fn drop(&mut self) {
        if let Some((buffer, _)) = self.buffer.take() {
            buffer.destroy();
        }
        for buffer in self.retired.drain(..) {
            buffer.destroy();
        }
    }
}

/// Bounded cache mapping `TextureView`s to their `BindGroup`s, stamped with the frame last used so
/// evicted pooled textures and resized targets are dropped promptly.
#[derive(Default)]
pub(crate) struct ViewBindGroupCache {
    entries: Vec<(wgpu::TextureView, wgpu::BindGroup, u64)>,
}

impl ViewBindGroupCache {
    /// Returns the cached bind group for `view` (updating its frame stamp), or builds and stores a
    /// new one while keeping at most `limit` entries.
    pub(crate) fn get_or_insert(
        &mut self,
        view: &wgpu::TextureView,
        frame: u64,
        limit: usize,
        build: impl FnOnce() -> wgpu::BindGroup,
    ) -> wgpu::BindGroup {
        if let Some(pos) = self.entries.iter().position(|(v, _, _)| v == view) {
            self.entries[pos].2 = frame;
            return self.entries[pos].1.clone();
        }

        let group = build();

        if limit > 0 {
            if self.entries.len() >= limit {
                self.entries.remove(0);
            }
            self.entries.push((view.clone(), group.clone(), frame));
        }

        group
    }

    /// Drops cached entries not used within `max_idle_frames` of `current_frame`.
    pub(crate) fn retain_recent(&mut self, current_frame: u64, max_idle_frames: u64) {
        self.entries
            .retain(|(_, _, used)| current_frame.saturating_sub(*used) <= max_idle_frames);
    }

    /// Clears all cached entries (e.g. after a device replacement).
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}
