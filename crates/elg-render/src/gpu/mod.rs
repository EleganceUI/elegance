//! The wgpu device, offscreen targets and the pipelines that draw a [`Scene`](crate::display::Scene).

mod blit;
mod blur;
mod context;
mod external;
mod frame;
mod glyphs;
mod images;
mod paths;
mod pipeline_cache;
mod pipeline_settings;
mod present;
mod quad;
mod quads;
mod renderer;
mod retention;
mod target;
mod tiles;
mod video;

pub use blit::Blit;
pub use blur::{Blur, Blurred, Channels, downsample_factor};
pub use context::{AdapterKind, Effects, EffectsSetting, ErrorLog, GpuContext, GpuOptions};
pub use external::{
    ExternalBackend, ImportedTexture, Retire, announce_importer, set_external_backend,
    withdraw_importer,
};
pub use frame::{FrameOutcome, FrameRenderer};
pub use glyphs::{GlyphAtlas, GlyphMode, GlyphPlacement, GlyphPlacements, key as glyph_key};
pub use images::{MipPipeline, TextureCache};
pub use paths::{MASK_FORMAT, MASK_SAMPLES, MaskKey, PathMask, PathMasks};
pub use pipeline_cache::{CacheIdentity, DEFAULT_CAP as PIPELINE_CACHE_CAP, PipelineCacheStore};
pub use pipeline_settings::PipelineCacheSettings;
pub use present::{RawWindow, Shown, SurfacePresenter};
pub use quad::{Draw, Kind, LazyQuadPipeline, Paint, QuadInstance, QuadPipeline, Run};
pub use quads::{
    BlurSpec, Pass, Plan, QuadBatch, ReaderSpec, Source, TileOptions, build_plan, build_plan_ahead,
    build_plan_framed, build_plan_in, build_plan_tiled, clear_color,
};
pub use renderer::{RenderReport, Renderer};
pub use retention::{Idle, Limits, Retained, Stamp, evict, share_budget};
pub use target::{TARGET_FORMAT, Target};
pub use tiles::{TILE_SIDE, TileCache, TileKey, TileLookup, TileUse};
pub use video::VideoTextures;
