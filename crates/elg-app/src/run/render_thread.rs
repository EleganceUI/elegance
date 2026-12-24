//! The render thread: what it reports and when it ends a window.

use super::*;

impl Run<'_> {
    /// Whether the render thread has removed the window, which it is waited for.
    /// Takes a window that goes off the screen and off the render thread: hidden first, so that nothing of it is seen
    /// after what it showed is let go of (a window whose surface went first showed the window system's blank, white,
    /// for the frames until it was destroyed). True when the render thread let go of it and it may be destroyed; false
    /// when it may still draw in it, and the window is left hidden to the end of the run.
    pub(super) fn take_down(&mut self, window: WindowId) -> bool {
        if let Some(platform_window) = self.platform().window(window) {
            platform_window.hide();
        }

        let removed = self.remove_from_render_thread(window);

        if removed && let Some(thread) = &self.thread {
            drop(thread.take_held(render_id(window)));
        }

        removed
    }

    pub(super) fn remove_from_render_thread(&mut self, window: WindowId) -> bool {
        let sequence = self
            .mailbox
            .post_command(RenderCommand::RemoveWindow(render_id(window)));

        self.wait_render(sequence, REMOVE_TIMEOUT)
    }

    /// Turns until the app quits.
    pub(super) fn turns(&mut self) {
        while !self.quit {
            self.turn(Pacing::Blocking);
        }
    }

    /// Windows whose content says something changed need a frame.
    pub(super) fn poll_changes(&mut self) {
        elg_core::elg_zone!("poll changes");

        for live in &mut self.live {
            if !live.closed && live.content.changed() {
                live.dirty = true;
            }
        }

        self.pass_changes_up();
        self.sync_menus();
    }

    /// A render thread that has ended while the run goes on ends the run: nothing more is drawn.
    pub(super) fn check_render_thread(&mut self) {
        elg_core::elg_zone!("check the render thread");

        let ended = self.thread.as_ref().is_some_and(RenderThread::is_finished);

        if ended && self.render_error.is_none() {
            let error = self
                .thread
                .as_ref()
                .and_then(RenderThread::error)
                .unwrap_or_else(|| Error::gpu("the render thread ended"));

            self.render_error = Some(error);
            self.quit = true;
        }
    }
}
