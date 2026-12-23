//! Frame pacing, live-resize coordination, initial-frame cloaking, and OS surface presentation
//! hooks (macOS Metal layer, Windows DirectComposition).

pub(in crate::windowing) mod cloak;
pub(in crate::windowing) mod composition;
pub(in crate::windowing) mod display_clock;
pub(in crate::windowing) mod live_resize;
pub(in crate::windowing) mod metal_layer;
pub(in crate::windowing) mod vulkan_swapchain;
