//! Plain-data frame payloads handed over by producers, built and validated without a graphics API.

mod dxgi;
mod iosurface;
pub(crate) mod vulkan_fd;

pub use dxgi::{DxgiSharedHandle, SharedFence};
pub use iosurface::{IoSurfaceFrame, SharedEvent};
pub use vulkan_fd::{VulkanOpaqueFd, VulkanRelease};
