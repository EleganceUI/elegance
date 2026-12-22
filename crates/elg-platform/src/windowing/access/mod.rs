//! What gives the tree of a window to the screen readers of the system: AccessKit's adapter of each system, which
//! this module drives with the window that winit made and the events it tells of it. (The tree itself is made in
//! `access`.)
//!
//! The adapter of each system is a file of its own: macOS subclasses the view of the window (VoiceOver), Windows the
//! window (UI Automation), and Linux talks to the AT-SPI bus. Elsewhere a window has no adapter.
//!
//! What a screen reader asks comes on a thread of the adapter's, or inside the window's own procedure: it is sent to
//! the loop with its proxy, and the platform answers it on its own thread, in a turn.

use crate::windowing::Wake;
use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};
use winit::event::WindowEvent;
use winit::event_loop::EventLoopProxy;
use winit::window::{Window, WindowId};

mod tree;

pub(in crate::windowing) use tree::{action_of, convert};

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;

#[cfg(windows)]
#[path = "windows.rs"]
mod system;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
#[path = "none.rs"]
mod system;

/// What a screen reader asked of a window.
#[derive(Debug)]
pub(super) enum AccessRequest {
    /// It began to look at the window: the whole tree is wanted.
    InitialTree,
    /// It asks for something to be done to a node.
    Action(ActionRequest),
    /// It stopped looking at the window.
    Deactivated,
}

/// A request of a screen reader, with the window that it is for.
#[derive(Debug)]
pub(super) struct AccessEvent {
    pub(super) window: WindowId,
    pub(super) request: AccessRequest,
}

/// Sends what a screen reader asks of one window to the loop. It is every handler that an adapter is given.
#[derive(Clone)]
struct Forward {
    window: WindowId,
    proxy: EventLoopProxy<Wake>,
}

impl Forward {
    fn send(&self, request: AccessRequest) {
        let event = AccessEvent {
            window: self.window,
            request,
        };

        // A loop that is gone has no window to answer for.
        let _ = self.proxy.send_event(Wake::Access(event));
    }
}

impl ActivationHandler for Forward {
    /// The tree is made on the thread of the loop, which is told: none is given here, and the adapter waits for the
    /// first update.
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.send(AccessRequest::InitialTree);

        None
    }
}

impl ActionHandler for Forward {
    fn do_action(&mut self, request: ActionRequest) {
        self.send(AccessRequest::Action(request));
    }
}

impl DeactivationHandler for Forward {
    fn deactivate_accessibility(&mut self) {
        self.send(AccessRequest::Deactivated);
    }
}

/// The adapter of one window.
pub(super) struct AccessAdapter {
    system: system::Adapter,
}

impl AccessAdapter {
    /// The adapter of `window`, whose requests go to the loop through `proxy`. It must be made before the window is
    /// first shown, as the adapters of the systems hook into it; none for a window that is shown already, or where the
    /// system has no adapter.
    pub(super) fn new(window: &Window, proxy: EventLoopProxy<Wake>) -> Option<Self> {
        if window.is_visible() == Some(true) {
            return None;
        }

        let forward = Forward {
            window: window.id(),
            proxy,
        };

        system::Adapter::new(window, forward).map(|system| Self { system })
    }

    /// Takes what winit told of the window that the adapter of the system needs: whether it has the focus, and on
    /// Linux where it is.
    pub(super) fn process_event(&mut self, window: &Window, event: &WindowEvent) {
        self.system.process_event(window, event);
    }

    /// Gives the screen reader the tree that `make` makes, only if one is looking at the window.
    pub(super) fn update_if_active(&mut self, make: impl FnOnce() -> TreeUpdate) {
        self.system.update_if_active(make);
    }
}
