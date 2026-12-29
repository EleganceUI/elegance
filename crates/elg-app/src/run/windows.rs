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
        if self.app.shared.quit.swap(false, Ordering::SeqCst) && !self.quit {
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

    /// Opens any top-level app windows queued via [`AppHandle::open_window`] since the last turn.
    pub(super) fn process_queued_windows(&mut self) {
        let queued = crate::app::take_queued_windows(self.app.shared.id);

        if queued.is_empty() {
            return;
        }

        for item in queued {
            self.open_app_window(item);
        }
    }

    fn open_app_window(&mut self, mut queued: crate::app::QueuedWindow) {
        if self.quit || queued.state.close_agreed.replace(false) {
            self.cancel_queued_window(&queued.state);

            return;
        }

        if queued.state.close_requested.replace(false) {
            let handle = WindowHandle::of(queued.state.clone());

            if self.app.closing.ask(Some(handle), false) == CloseAnswer::Proceed {
                self.cancel_queued_window(&queued.state);

                return;
            }
        }

        let native_menus = self
            .platform
            .as_deref()
            .is_some_and(|platform| platform.shows_menus());
        let bar = &self.app.menu_bar;

        queued.content.attach_events(&self.app.events);
        queued.content.attach_deep_links(&self.app.deep_links);
        queued
            .content
            .attach_menu_bar(bar, &self.app.handle(), bar.is_in_window(native_menus));

        let platform_desc = queued.desc.for_platform();
        let state = queued.state;
        let index = match self.make_live_with_state(
            &platform_desc,
            queued.content,
            None,
            Some(state.clone()),
        ) {
            Ok(index) => index,
            Err(error) => {
                elg_core::log_warning(&format!("could not open window: {error}"));
                self.cancel_queued_window(&state);

                return;
            }
        };

        let id = self.live[index].id;

        self.live[index].native_menus = native_menus;
        self.live[index].background = queued.desc.background;
        self.live[index].draws_clear = queued.desc.transparent;
        self.live[index].opacity = queued.desc.opacity;

        // Attach native menus before the first frame so client height reflects the menu bar (Windows).
        self.sync_menus_for(id);

        if let Err(error) = self.finish_open_live_window(index, None) {
            elg_core::log_warning(&format!("could not open window: {error}"));
            self.cancel_queued_window(&state);
        }
    }

    pub(super) fn cancel_queued_window(&mut self, state: &WindowState) {
        state.mark_closed();
        state.presentation.borrow_mut().end();
        flush_effects();
        self.fire_close_callbacks(state);
    }

    pub(super) fn fire_close_callbacks(&mut self, state: &WindowState) {
        let callbacks = state.take_close_callbacks();

        if callbacks.is_empty() {
            return;
        }

        for callback in callbacks {
            run_app_code(AppCode::EventHandler, callback);
        }

        flush_effects();
    }

    /// Opens a live window during the run, attaches it to the render backend, draws its first
    /// frame unseen, waits up to the first-frame timeout, collects results, and shows it.
    pub(super) fn open_live_window(
        &mut self,
        desc: &elg_platform::WindowDesc,
        content: Box<dyn WindowContent>,
        popup: Option<PopupLive>,
        see_through: Option<bool>,
    ) -> Result<WindowId, Error> {
        let index = self.make_live(desc, content, popup)?;

        self.finish_open_live_window(index, see_through)
    }

    fn finish_open_live_window(
        &mut self,
        index: usize,
        see_through: Option<bool>,
    ) -> Result<WindowId, Error> {
        let id = self.live[index].id;
        let see_through = see_through.unwrap_or(self.live[index].see_through);

        let added = {
            let platform = self.platform.as_deref().expect("there");

            platform
                .window(id)
                .ok_or_else(|| Error::new(ErrorKind::Platform, "a window is not there"))
                .and_then(|window| {
                    // SAFETY: `Run::teardown_live_window` removes the window from the render thread
                    // (and drains any held image) before destroying it, and `Run::teardown` leaks
                    // `platform` if the render thread does not stop.
                    unsafe {
                        self.backend
                            .as_mut()
                            .expect("the backend is there")
                            .add_window(render_id(id), window, see_through)
                    }
                })
        };

        match added {
            Ok(command) => {
                self.mailbox.post_command(command);
            }
            Err(error) => {
                self.live.remove(index);
                self.platform().destroy_window(id);

                return Err(error);
            }
        }

        set_frame_time(seconds_now());

        // On the screen and unseen, so that the first frame is drawn in a window that is there,
        // and seen once it is.
        if let Some(window) = self.platform().window(id) {
            window.show_unseen();
        }

        self.post_frame(index);

        // Shown once its first frame is drawn, so that it does not appear blank.
        let last = self.live[index].last_frame;

        self.wait_render(last, self.app.first_frame_timeout.get());
        self.collect_results();
        self.show_window(id);

        Ok(id)
    }

    /// Stops any active IME, notifies window state flags and presentation callbacks (flushing
    /// effects while the window's view scope is still alive), and (unless `defer_destroy`, where
    /// [`Run::finish`] releases content and destroys the window) drops content, removes the window
    /// from the render thread, and destroys the platform window.
    pub(super) fn teardown_live_window(&mut self, index: usize, defer_destroy: bool) {
        let id = self.live[index].id;

        // If this window (or popup) started platform IME, stop it before closing.
        if self.live[index].text_input_active {
            self.live[index].text_input_active = false;
            let (target, _) = self.text_input_target(id);

            self.stop_text_input_in(target);
        }

        let state = self.live[index].state.clone();

        self.live[index].closed = true;
        state.mark_closed();
        state
            .presentation
            .borrow_mut()
            .close(&mut self.closed_calls);
        self.perf.remove_window(id.0);

        // Let effects in the window's view scope observe that the window is gone before its
        // content (and reactive scope) is dropped.
        flush_effects();
        self.fire_close_callbacks(&state);

        if defer_destroy {
            return;
        }

        // Release view mount and reactive state unconditionally so a `take_down` timeout never
        // leaks them.
        if let Some(current) = self.live.iter().position(|w| w.id == id) {
            self.live[current].content = Box::new(Gone);

            if let Some(popup) = &mut self.live[current].popup {
                popup.scope = None;
            }
        }

        let _ = run_lifecycle_actions();
        flush_effects();

        if !self.take_down(id) {
            // The render thread may still draw in it: it is left hidden to the end of the run,
            // when the render thread is stopped before any window is destroyed.
            return;
        }

        if let Some(current) = self.live.iter().position(|w| w.id == id) {
            let gone = self.live.remove(current);

            drop(gone);
        }

        self.platform().destroy_window(id);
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
        let closing_last = self.open_windows() <= 1;

        self.teardown_live_window(index, closing_last);

        if closing_last {
            self.quit = true;
        }
    }
}
