//! Graphics-API importers that turn external frame payloads into textures of the renderer's device.

#[cfg(target_os = "windows")]
pub(super) mod dx12;
#[cfg(target_os = "macos")]
pub(super) mod metal;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod shared;
#[cfg(target_os = "linux")]
pub(super) mod vulkan;
