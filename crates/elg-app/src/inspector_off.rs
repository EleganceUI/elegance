//! What stands for the inspector in a build without the `inspector` feature: it never opens, and
//! F12 is the app's.

use elg_platform::{InputEvent, WindowId};

/// What the run keeps of the inspector, which there is none of.
pub(crate) struct Host;

impl Host {
    pub fn new(_enabled: bool) -> Self {
        Self
    }

    pub fn is_tool(&self, _window: WindowId) -> bool {
        false
    }

    pub fn on_target_frame(
        &mut self,
        _window: WindowId,
        _scene: &mut elg_render::display::Scene,
        _build_seconds: f64,
        _now: f64,
    ) {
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
