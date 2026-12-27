//! Pool of transient offscreen textures (layer targets, blur intermediates, backdrop snapshots)
//! reused across frames to avoid per-frame VRAM allocation churn.

use crate::gpu::GpuContext;
use std::collections::HashMap;

/// Maximum bytes of idle transient textures kept between frames.
const POOL_BUDGET: u64 = 32 << 20;

/// How many frames an unused texture stays in the pool before eviction.
const MAX_IDLE_FRAMES: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    usage: wgpu::TextureUsages,
}

struct Entry {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    last_used: u64,
    bytes: u64,
}

/// Rounds a transient texture dimension up to a coarse step so animated sizes (such as dragging a
/// blur radius slider) hit the same pooled textures instead of allocating a new texture every
/// frame.
pub(crate) fn bucket_side(n: u32, limit: u32) -> u32 {
    let n = n.max(1);
    let step = if n <= 64 {
        32
    } else if n <= 512 {
        64
    } else {
        128
    };
    let rounded = n.checked_next_multiple_of(step).unwrap_or(limit);
    rounded.min(limit).max(n)
}

/// Reusable pool of transient textures owned by a [`Renderer`](crate::gpu::Renderer).
#[derive(Default)]
pub(crate) struct TexturePool {
    free: HashMap<Key, Vec<Entry>>,
    total_bytes: u64,
}

impl TexturePool {
    /// Returns a pooled texture at least `(width, height)` in size (rounded up to a bucket step),
    /// or allocates a new one. Callers that sample the texture must account for the allocated
    /// dimensions (via `textureDimensions` and valid-region bounds).
    pub fn acquire(
        &mut self,
        context: &GpuContext,
        label: &'static str,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let limit = context.device.limits().max_texture_dimension_2d;
        let alloc_w = bucket_side(width, limit);
        let alloc_h = bucket_side(height, limit);
        self.acquire_exact(context, label, alloc_w, alloc_h, format, usage)
    }

    /// Returns a pooled texture matching exact `(width, height, format, usage)` or allocates a new
    /// one. Used when hardware edge clamping relies on the exact texture dimensions.
    pub fn acquire_exact(
        &mut self,
        context: &GpuContext,
        label: &'static str,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let width = width.max(1);
        let height = height.max(1);
        let key = Key {
            format,
            width,
            height,
            usage,
        };

        if let Some(entries) = self.free.get_mut(&key)
            && let Some(entry) = entries.pop()
        {
            self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
            if entries.is_empty() {
                self.free.remove(&key);
            }

            return (entry.texture, entry.view);
        }

        let texture = context.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        (texture, view)
    }

    /// Returns a transient texture to the pool after its frame's commands have been submitted.
    pub fn release(&mut self, texture: wgpu::Texture, view: wgpu::TextureView, frame: u64) {
        let format = texture.format();
        let width = texture.width();
        let height = texture.height();
        let usage = texture.usage();
        let bytes = u64::from(width) * u64::from(height) * bytes_per_pixel(format);

        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.free
            .entry(Key {
                format,
                width,
                height,
                usage,
            })
            .or_default()
            .push(Entry {
                texture,
                view,
                last_used: frame,
                bytes,
            });
    }

    /// Evicts stale entries and trims the pool back within [`POOL_BUDGET`], explicitly destroying
    /// evicted textures so WebGPU frees VRAM immediately instead of waiting on JS GC.
    pub fn end_frame(&mut self, current_frame: u64) {
        self.free.retain(|_, entries| {
            entries.retain(|entry| {
                let keep = current_frame.saturating_sub(entry.last_used) <= MAX_IDLE_FRAMES;
                if !keep {
                    self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
                    entry.texture.destroy();
                }
                keep
            });
            !entries.is_empty()
        });

        while self.total_bytes > POOL_BUDGET {
            let oldest = self
                .free
                .iter()
                .filter_map(|(key, entries)| {
                    entries
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, entry)| entry.last_used)
                        .map(|(idx, entry)| (*key, idx, entry.last_used))
                })
                .min_by_key(|(_, _, last_used)| *last_used);

            let Some((key, idx, _)) = oldest else {
                break;
            };

            if let Some(entries) = self.free.get_mut(&key) {
                let removed = entries.swap_remove(idx);
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                removed.texture.destroy();
                if entries.is_empty() {
                    self.free.remove(&key);
                }
            }
        }
    }
}

impl Drop for TexturePool {
    fn drop(&mut self) {
        for (_, entries) in self.free.drain() {
            for entry in entries {
                entry.texture.destroy();
            }
        }
    }
}

fn bytes_per_pixel(format: wgpu::TextureFormat) -> u64 {
    match format {
        wgpu::TextureFormat::R8Unorm => 1,
        wgpu::TextureFormat::R16Float => 2,
        wgpu::TextureFormat::Rgba8Unorm
        | wgpu::TextureFormat::Rgba8UnormSrgb
        | wgpu::TextureFormat::Bgra8Unorm
        | wgpu::TextureFormat::Bgra8UnormSrgb => 4,
        wgpu::TextureFormat::Rgba16Float => 8,
        wgpu::TextureFormat::Rgba32Float => 16,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::{GpuOptions, TARGET_FORMAT};

    #[test]
    fn transient_dimensions_round_up_to_coarse_buckets_clamped_to_device_limit() {
        assert_eq!(bucket_side(0, 8192), 32);
        assert_eq!(bucket_side(1, 8192), 32);
        assert_eq!(bucket_side(32, 8192), 32);
        assert_eq!(bucket_side(33, 8192), 64);
        assert_eq!(bucket_side(65, 8192), 128);
        assert_eq!(bucket_side(240, 8192), 256);
        assert_eq!(bucket_side(244, 8192), 256);
        assert_eq!(bucket_side(950, 8192), 1024);
        assert_eq!(bucket_side(1010, 8192), 1024);
        assert_eq!(bucket_side(4090, 4096), 4096);
        assert_eq!(bucket_side(4000, 4050), 4050);
    }

    #[test]
    fn texture_pool_reuses_bucketed_textures_across_changing_sizes_and_evicts_idle_ones() {
        let Ok(context) = GpuContext::new(GpuOptions::from_env()) else {
            return;
        };
        let mut pool = TexturePool::default();
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;

        for step in 0..20_u32 {
            let (tex, view) = pool.acquire(
                &context,
                "layer target",
                200 + step,
                140 + step,
                TARGET_FORMAT,
                usage,
            );
            assert_eq!((tex.width(), tex.height()), (256, 192));
            pool.release(tex, view, u64::from(step));
            pool.end_frame(u64::from(step));
        }

        assert_eq!(pool.free.len(), 1);
        assert_eq!(pool.free.values().map(Vec::len).sum::<usize>(), 1);

        pool.end_frame(20 + MAX_IDLE_FRAMES + 1);
        assert!(pool.free.is_empty());
        assert_eq!(pool.total_bytes, 0);
        assert_eq!(context.errors().count(), 0);
    }
}
