//! The wgpu device, offscreen targets and, in time, the pipelines that draw a scene.

mod context;
mod target;

pub use context::{AdapterKind, Effects, EffectsSetting, ErrorLog, GpuContext, GpuOptions};
pub use target::{TARGET_FORMAT, TARGET_VIEW_FORMAT, Target};
