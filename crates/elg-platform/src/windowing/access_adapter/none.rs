//! A system that AccessKit has no adapter for: a window has none.

use super::Forward;
use accesskit::TreeUpdate;
use winit::event::WindowEvent;
use winit::window::Window;

pub(super) struct Adapter;

impl Adapter {
    pub(super) fn new(_window: &Window, _forward: Forward) -> Option<Self> {
        None
    }

    pub(super) fn process_event(&mut self, _window: &Window, _event: &WindowEvent) {}

    pub(super) fn update_if_active(&mut self, _make: impl FnOnce() -> TreeUpdate) {}
}
