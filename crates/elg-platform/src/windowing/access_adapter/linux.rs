//! The screen readers of a Linux desktop (Orca), over the AT-SPI bus: AccessKit's adapter is not tied to the window,
//! and is told where the window is and whether it has the focus, which the bus has no other way to learn.
//!
//! Under Wayland a program cannot learn where its window is: the place is then the origin, as winit says.

use super::Forward;
use accesskit::{Rect, TreeUpdate};
use winit::event::WindowEvent;
use winit::window::Window;

pub(super) struct Adapter {
    adapter: accesskit_unix::Adapter,
}

impl Adapter {
    pub(super) fn new(_window: &Window, forward: Forward) -> Option<Self> {
        let adapter = accesskit_unix::Adapter::new(forward.clone(), forward.clone(), forward);

        Some(Self { adapter })
    }

    pub(super) fn process_event(&mut self, window: &Window, event: &WindowEvent) {
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => self.tell_bounds(window),
            WindowEvent::Focused(focused) => self.adapter.update_window_focus_state(*focused),
            _ => {}
        }
    }

    pub(super) fn update_if_active(&mut self, make: impl FnOnce() -> TreeUpdate) {
        self.adapter.update_if_active(make);
    }

    /// The window with its decorations, and the part of it that has content, in pixels of the screen.
    fn tell_bounds(&mut self, window: &Window) {
        let outer_at = window.outer_position().unwrap_or_default();
        let inner_at = window.inner_position().unwrap_or_default();
        let outer_size = window.outer_size();
        let inner_size = window.inner_size();
        let rect = |x: i32, y: i32, width: u32, height: u32| {
            Rect::from_origin_size(
                (f64::from(x), f64::from(y)),
                (f64::from(width), f64::from(height)),
            )
        };

        self.adapter.set_root_window_bounds(
            rect(outer_at.x, outer_at.y, outer_size.width, outer_size.height),
            rect(inner_at.x, inner_at.y, inner_size.width, inner_size.height),
        );
    }
}
