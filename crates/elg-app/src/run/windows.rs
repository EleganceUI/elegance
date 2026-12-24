//! Keeping the windows: contents, exposure, damage and closing.

use super::*;
use crate::CloseAnswer;

impl Run<'_> {
    /// Lets each window's content see what the turn did, once effects have run: what became
    /// disabled lets go, what moved is looked at again, and what was waiting is done, as an event
    /// handler.
    pub(super) fn update_contents(&mut self) {
        elg_core::elg_zone!("update contents");

        set_frame_time(seconds_now());

        for index in 0..self.live.len() {
            if self.live[index].closed {
                continue;
            }

            let live = &mut self.live[index];
            let handle = live.handle.clone();
            let mut needs_frame = false;

            run_app_code(AppCode::EventHandler, || {
                needs_frame = live.content.update(&handle);
            });

            flush_effects();

            if needs_frame {
                self.live[index].dirty = true;
            }

            #[cfg(feature = "inspector")]
            if self.live[index].content.take_remounted()
                && self.inspector.target() == Some(self.live[index].id)
            {
                self.close_inspector();
            }
        }
    }

    /// Has the next frame of the window shown again: what the window system had of it is gone.
    pub(super) fn mark_exposed(&mut self, window: WindowId) {
        if let Some(live) = self.live.iter_mut().find(|w| w.id == window && !w.closed) {
            live.exposed = true;
        }
    }

    pub(super) fn mark_dirty(&mut self, window: WindowId) {
        if let Some(live) = self.live.iter_mut().find(|w| w.id == window && !w.closed) {
            live.dirty = true;
            live.event_since.get_or_insert_with(seconds_now);
        }
    }

    /// Closes the windows that were asked to close since the last turn, and quits if the app was asked to, as far as
    /// the app agrees.
    pub(super) fn close_what_was_asked(&mut self) {
        // An app whose last window has closed in this turn is over, and one that agrees to quit is not asked about its
        // windows as well.
        if self.app.quit.swap(false, Ordering::SeqCst) && !self.quit {
            self.quit = self.app.closing.ask(None, true) == CloseAnswer::Proceed;
        }

        if !self.quit {
            for window in self.windows_with(|state| &state.close_requested) {
                self.ask_to_close(window);
            }
        }

        // The effects of what the app did when it was asked, one of which can agree.
        flush_effects();

        for window in self.windows_with(|state| &state.close_agreed) {
            self.close_window(window);
        }

        self.quit |= self.app.closing.take_quit();
    }

    /// The open windows for which the flag was set since this was last asked.
    fn windows_with(&self, flag: impl Fn(&WindowState) -> &std::cell::Cell<bool>) -> Vec<WindowId> {
        self.live
            .iter()
            .filter(|w| flag(&w.state).replace(false) && !w.closed)
            .map(|w| w.id)
            .collect()
    }

    /// Closes the window if the app lets it go. Only windows of the app are asked about.
    pub(super) fn ask_to_close(&mut self, window: WindowId) {
        let Some(live) = self.live.iter().find(|w| w.id == window && !w.closed) else {
            return;
        };

        if live.popup.is_none() && !self.inspector.is_tool(window) {
            let handle = live.handle.clone();

            if self.app.closing.ask(Some(handle), self.open_windows() <= 1) == CloseAnswer::Stay {
                return;
            }
        }

        self.close_window(window);
    }

    /// How many windows of the app are open. The inspector is not one, and neither is a popup.
    fn open_windows(&self) -> usize {
        self.live
            .iter()
            .filter(|w| !w.closed && w.popup.is_none() && !self.inspector.is_tool(w.id))
            .count()
    }

    pub(super) fn close_window(&mut self, window: WindowId) {
        if !self.live.iter().any(|w| w.id == window && !w.closed) {
            return;
        }

        // The inspector is not an app window: closing it does not quit. The window it shows takes it
        // along when that closes, so that it is never the last window left.
        #[cfg(feature = "inspector")]
        {
            if self.inspector.is_tool(window) {
                self.close_inspector();

                return;
            }

            if self.inspector.target() == Some(window) {
                self.close_inspector();
            }
        }

        // What floats near a window goes with it.
        self.destroy_popups_of(window);

        let Some(index) = self.live.iter().position(|w| w.id == window && !w.closed) else {
            return;
        };
        let open = self.open_windows();

        self.live[index].closed = true;
        self.live[index].state.open.set(false);
        self.live[index].state.fullscreen.gone();
        self.live[index].state.facts.gone();
        self.live[index]
            .state
            .presentation
            .borrow_mut()
            .close(&mut self.closed_calls);
        self.perf.remove_window(window.0);

        if open <= 1 {
            self.quit = true;

            return;
        }

        if !self.take_down(window) {
            // The render thread may still draw in it: it is left hidden to the end of the run, when the render thread
            // is stopped before any window is destroyed.
            return;
        }

        let gone = self.live.remove(index);

        drop(gone);

        self.platform().destroy_window(window);
    }
}
