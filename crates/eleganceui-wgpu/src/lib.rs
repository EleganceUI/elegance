//! Shows what an app draws with wgpu in an Elegance view, through memory that the app's device and
//! the renderer's share, with no copy through the CPU.
//!
//! ```ignore
//! let adapter = pollster::block_on(eleganceui_wgpu::request_adapter(&instance))?;
//! let (mut bridge, image) = pollster::block_on(Bridge::new(&adapter, config))?;
//! // `GpuImageView(&image, mode: .fill)` shows the frames; the bridge goes to the thread that draws.
//! bridge.render(|frame| { /* draw with frame.render_pass(...) */ })?;
//! ```
//!
//! [`Bridge::new`] opens a device of its own and returns it with the [`GpuImage`] that its frames
//! appear in; the image stays on the thread of the UI, and the bridge goes to the producer thread.
//! Each frame is new memory, made for it, bounded by `Config::max_frames`: a frame lives until the
//! renderer has shown another and says it is done, and one it cannot vouch for is quarantined.
//! The renderer of Elegance has to draw on the same physical GPU as the bridge.
//!
//! # Backends
//!
//! The core (`engine`) knows no graphics API. A platform is a backend: a module of `backends/` with a
//! type that implements `backend::Backend` (it opens a producer device for an adapter of its API,
//! enabling through `wgpu::hal` what sharing needs), the `backend::Producer` that it makes (the
//! limits of the device, and a shareable image for a [`Config`]) and the `backend::SharedImage` of
//! each frame (draw into it, submit it with whatever hands the memory over, wait for it, and describe
//! it to the renderer by a payload of `elg_platform::gpu_image`). The renderer's side of the same
//! platform is its importer in `elg-platform`. A backend is chosen at run time by the API of the
//! adapter; one that is built for no adapter's API is `Error::Unsupported`, naming the API. To add
//! one, write the module and add one line to `backends()` in `backends/mod.rs`, the only file that says
//! which targets have which backends.
//!
//! Built here: Vulkan on Linux (file descriptors), Metal on macOS (IOSurface) and DX12 on
//! Windows (shared handles and a fence).

mod adapter;
mod backend;
mod backends;
mod bridge;
mod config;
mod draw;
mod engine;
mod error;
mod render;

pub use adapter::request_adapter;
pub use bridge::Bridge;
pub use config::Config;
pub use eleganceui::{GpuImage, GpuImageError, GpuImageOrigin};
pub use error::Error;
pub use render::{RenderAttachments, RenderFrame, RenderPassOptions};
pub use wgpu;
