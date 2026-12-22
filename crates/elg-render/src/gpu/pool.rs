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

/// Reusable pool of transient textures owned by a [`Renderer`](crate::gpu::Renderer).
#[derive(Default)]
pub(crate) struct TexturePool {
    free: HashMap<Key, Vec<Entry>>,
    total_bytes: u64,
}

impl TexturePool {
    /// Returns a pooled texture matching `(width, height, format, usage)` or allocates a new one.
    pub fn acquire(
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

    /// Evicts stale entries and trims the pool back within [`POOL_BUDGET`].
    pub fn end_frame(&mut self, current_frame: u64) {
        self.free.retain(|_, entries| {
            entries.retain(|entry| {
                let keep = current_frame.saturating_sub(entry.last_used) <= MAX_IDLE_FRAMES;
                if !keep {
                    self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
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
                if entries.is_empty() {
                    self.free.remove(&key);
                }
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
