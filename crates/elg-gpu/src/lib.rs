//! The wgpu device, offscreen targets and, in time, the pipelines that draw a scene.

mod context;
mod images;
mod paths;
mod quad;
mod quads;
mod renderer;
mod target;

pub use context::{AdapterKind, Effects, EffectsSetting, ErrorLog, GpuContext, GpuOptions};
pub use images::{MipPipeline, TextureCache};
pub use paths::{MASK_FORMAT, MASK_SAMPLES, MaskKey, PathMask, PathMasks};
pub use quad::{Draw, Kind, LazyQuadPipeline, Paint, QuadInstance, QuadPipeline, Run};
pub use quads::{Pass, Plan, QuadBatch, Source, build_plan, clear_color};
pub use renderer::{RenderReport, Renderer};
pub use target::{TARGET_FORMAT, Target};
