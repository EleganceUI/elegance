//! UI Automation (Narrator and the other screen readers of Windows): AccessKit's adapter subclasses the window, and
//! answers the messages that UI Automation sends to it.

use super::Forward;
use accesskit::TreeUpdate;
use accesskit_windows::{HWND, SubclassingAdapter};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::event::WindowEvent;
use winit::window::Window;

pub(super) struct Adapter {
    adapter: SubclassingAdapter,
}

impl Adapter {
    pub(super) fn new(window: &Window, forward: Forward) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);

        // The window is not shown yet (the caller makes sure), which the adapter asks.
        let adapter = SubclassingAdapter::new(hwnd, forward.clone(), forward);

        Some(Self { adapter })
    }

    /// UI Automation follows the window's focus and place itself.
    pub(super) fn process_event(&mut self, _window: &Window, _event: &WindowEvent) {}

    pub(super) fn update_if_active(&mut self, make: impl FnOnce() -> TreeUpdate) {
        if let Some(events) = self.adapter.update_if_active(make) {
            events.raise();
        }
    }
}
