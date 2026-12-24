//! What stands for the inspector in a build without the `inspector` feature: it never opens, and
//! F12 is the app's.

use crate::perf_overlay::PerfSnapshot;
use elg_geometry::Size;
use elg_platform::{InputEvent, WindowId};

/// Per-frame context passed to the inspector when the target window builds a frame.
pub(crate) struct TargetFrame {
    pub build_seconds: f64,
    pub animating: bool,
    pub window_size: Size,
    pub pixel_size: (u32, u32),
    pub now: f64,
    pub perf: Option<PerfSnapshot>,
}

/// What the run keeps of the inspector, which there is none of.
pub(crate) struct Host;

impl Host {
    pub fn new(_enabled: bool) -> Self {
        Self
    }

    pub fn is_tool(&self, _window: WindowId) -> bool {
        false
    }

    pub fn target(&self) -> Option<WindowId> {
        None
    }

    pub fn on_target_frame(
        &mut self,
        _window: WindowId,
        _scene: &mut elg_render::display::Scene,
        frame: TargetFrame,
    ) {
        let _ = (
            frame.build_seconds,
            frame.animating,
            frame.window_size,
            frame.pixel_size,
            frame.now,
            frame.perf,
        );
    }

    pub fn on_target_presented(&mut self, _window: WindowId, _perf: PerfSnapshot, _now: f64) {}

    pub fn wants_idle_perf(&self, _now: f64) -> Option<WindowId> {
        None
    }

    pub fn take_perf_clear(&mut self) -> bool {
        false
    }

    pub fn has_active_damage(&self, _window: WindowId, _now: f64) -> bool {
        false
    }

    pub fn is_picking(&self, _window: WindowId) -> bool {
        false
    }

    pub fn pointer(&mut self, _window: WindowId, _event: &InputEvent) -> Option<bool> {
        None
    }

    pub fn tick(&mut self, _now: f64) {}

    pub fn next_deadline(&self) -> Option<f64> {
        None
    }

    pub fn key(
        &mut self,
        _window: WindowId,
        _event: &InputEvent,
        _inspectable: bool,
        _modal: bool,
    ) -> bool {
        false
    }
}
