//! The wgpu device, offscreen targets and the pipelines that draw a [`Scene`](crate::display::Scene).

mod blit;
mod blur;
mod context;
mod every_pipeline;
mod external;
mod frame;
mod glyphs;
mod helpers;
mod images;
mod paths;
mod pipeline_cache;
mod pipeline_settings;
mod pool;
mod present;
mod quad;
mod quads;
mod renderer;
mod retention;
mod shared_atlas;
mod target;
mod tiles;
mod timer;
mod video;

/// A buffer that holds `contents`: the size is rounded up to the copy alignment and the contents are
/// copied while it is mapped, as wgpu's `create_buffer_init` does it. A buffer that cannot be mapped is
/// not a panic: when the device is lost, or a validation error made the buffer invalid, it keeps
/// the zeros it was made with, and what uses it fails on the same lost device. wgpu has told the
/// context of the error that made it invalid, which counts it.
fn buffer_with_contents(
    device: &wgpu::Device,
    descriptor: &wgpu::util::BufferInitDescriptor,
) -> wgpu::Buffer {
    if descriptor.contents.is_empty() {
        return device.create_buffer(&wgpu::BufferDescriptor {
            label: descriptor.label,
            size: 0,
            usage: descriptor.usage,
            mapped_at_creation: false,
        });
    }

    let unpadded = descriptor.contents.len() as wgpu::BufferAddress;
    let alignment = wgpu::COPY_BUFFER_ALIGNMENT;
    let size = unpadded.next_multiple_of(alignment).max(alignment);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: descriptor.label,
        size,
        usage: descriptor.usage,
        mapped_at_creation: true,
    });

    if let Ok(mut view) = buffer.get_mapped_range_mut(..) {
        view.slice(..descriptor.contents.len())
            .copy_from_slice(descriptor.contents);
    }

    buffer.unmap();

    buffer
}

/// The surface of a window, as [`GpuContext::new_for_surface`] makes it.
pub type WindowSurface = wgpu::Surface<'static>;

pub use blit::{Blit, BlitTarget, SharedBlit};
pub use blur::{Blur, Blurred, Channels, downsample_factor};
pub use context::{
    AdapterKind, Effects, EffectsSetting, ErrorLog, GpuContext, GpuOptions, best_adapter,
};
pub use every_pipeline::make_every_pipeline;
pub use external::{
    ExternalBackend, ImportedTexture, Retire, announce_importer, set_external_backend,
    withdraw_importer,
};
pub use frame::{FrameOutcome, FrameRenderer};
pub use glyphs::{
    GlyphAtlas, GlyphMode, GlyphPlacement, GlyphPlacements, Subscription, key as glyph_key,
};
pub use images::{MipPipeline, TextureCache};
pub use paths::{MASK_FORMAT, MASK_SAMPLES, MaskKey, PathMask, PathMasks};
pub use pipeline_cache::{CacheIdentity, DEFAULT_CAP as PIPELINE_CACHE_CAP, PipelineCacheStore};
pub use pipeline_settings::PipelineCacheSettings;
pub(crate) use pool::TexturePool;
pub use present::{
    CustomDraw, CustomDrawArgs, CustomSwapchain, HeldImage, RawWindow, Shown, StepTarget,
    SurfacePresenter, SurfaceSource, SwapchainMaker,
};
pub use quad::{Draw, Kind, LazyQuadPipeline, Paint, QuadInstance, QuadPipeline, Run};
pub use quads::{
    BlurSpec, Pass, Plan, QuadBatch, ReaderSpec, Source, TileOptions, build_plan, build_plan_ahead,
    build_plan_framed, build_plan_in, build_plan_tiled, clear_color,
};
pub use renderer::{RenderReport, Renderer};
pub use retention::{Idle, Limits, Retained, Stamp, evict, share_budget};
pub use shared_atlas::{Member, SharedAtlas};
pub use target::{TARGET_FORMAT, Target};
pub use tiles::{TILE_SIDE, TileCache, TileKey, TileLookup, TileUse};
pub use timer::GpuTimer;
pub use video::VideoTextures;
