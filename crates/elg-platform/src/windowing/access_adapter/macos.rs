//! VoiceOver: AccessKit's adapter subclasses the view of the window, which is where macOS asks for what it shows.

use super::Forward;
use accesskit::TreeUpdate;
use accesskit_macos::SubclassingAdapter;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::event::WindowEvent;
use winit::window::Window;

pub(super) struct Adapter {
    adapter: SubclassingAdapter,
}

impl Adapter {
    pub(super) fn new(window: &Window, forward: Forward) -> Option<Self> {
        let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };

        // SAFETY: the view is that of the window and alive now, the adapter keeps it retained for as long as it lives,
        // and this is the main thread, where the window was made. It is made before anything observes the view (the
        // layer of the surface and the system's controls come after), as the adapter asks.
        let adapter =
            unsafe { SubclassingAdapter::new(handle.ns_view.as_ptr(), forward.clone(), forward) };

        Some(Self { adapter })
    }

    pub(super) fn process_event(&mut self, _window: &Window, event: &WindowEvent) {
        if let WindowEvent::Focused(focused) = event
            && let Some(events) = self.adapter.update_view_focus_state(*focused)
        {
            events.raise();
        }
    }

    pub(super) fn update_if_active(&mut self, make: impl FnOnce() -> TreeUpdate) {
        if let Some(events) = self.adapter.update_if_active(make) {
            events.raise();
        }
    }
}
