//! The inspector and the windows of tools.

use super::*;

impl Run<'_> {
    /// A window closes: its callbacks are handed over, and it goes. The last window closing ends the
    /// app, and is taken down with the rest at the end of the run.
    /// Does what F12 asked of the inspector.
    pub(super) fn process_inspector(&mut self) {
        let Some(toggle) = self.inspector.take_pending() else {
            return;
        };

        match toggle {
            crate::inspector::Toggle::Close => self.close_inspector(),
            crate::inspector::Toggle::Open(target) => {
                // One at a time: it moves to the window that asked.
                self.close_inspector();
                self.open_inspector(target);
            }
        }
    }

    pub(super) fn open_inspector(&mut self, target: WindowId) {
        let Some(index) = self.live_index(target) else {
            return;
        };
        let name = match self.live[index].title.as_str() {
            "" => "Window".to_owned(),
            title => title.to_owned(),
        };
        let place = self.inspector.place();
        let desc = elg_platform::WindowDesc {
            title: format!("Inspector — {name}"),
            size: place.map_or((860.0, 560.0), |place| place.size),
            position: place.and_then(|place| place.position),
            ..elg_platform::WindowDesc::default()
        };
        let Some(tree) = self.live[index].content.inspected() else {
            return;
        };
        let (view, model) = crate::inspector::make(&name, tree);

        model.set_target(self.live[index].handle.clone());
        let now = seconds_now();
        self.perf.set_inspector_watching(true, now);
        self.perf
            .set_adapter(self.thread.as_ref().and_then(RenderThread::adapter));
        let hertz = self.live[index]
            .refresh_told
            .map_or(60.0, |milli| milli as f32 / 1000.0);
        model.set_perf(self.perf.snapshot(render_id(target).0, hertz, now));

        let content = ViewContent::new(view);

        match self.open_tool_window(&desc, Box::new(content)) {
            Ok(tool) => self.inspector.opened(tool, target, model),
            Err(error) => {
                self.perf.set_inspector_watching(false, seconds_now());
                elg_core::log_warning(&format!("the inspector can't open: {error}"));
            }
        }
    }

    pub(super) fn close_inspector(&mut self) {
        let Some(tool) = self.inspector.tool() else {
            return;
        };

        self.perf.set_inspector_watching(false, seconds_now());

        match self.platform().window(tool).map(place_of) {
            Some(place) => self.inspector.closed_at(place),
            None => self.inspector.closed(),
        }

        self.close_tool_window(tool);
    }

    /// Opens a window of the app's own, which is not one of its windows, during the run.
    pub(super) fn open_tool_window(
        &mut self,
        desc: &elg_platform::WindowDesc,
        content: Box<dyn WindowContent>,
    ) -> Result<WindowId, Error> {
        let index = self.make_live(desc, content, None)?;
        let id = self.live[index].id;

        let added = {
            let platform = self.platform.as_deref().expect("there");

            platform
                .window(id)
                .ok_or_else(|| Error::new(ErrorKind::Platform, "a window is not there"))
                .and_then(|window| {
                    // SAFETY: `Run::close_tool_window` removes the window from the render thread
                    // (and drains any held image) before destroying it, and `Run::teardown` leaks
                    // `platform` if the render thread does not stop.
                    unsafe {
                        self.backend
                            .as_mut()
                            .expect("the backend is there")
                            .add_window(render_id(id), window, self.live[index].see_through)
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

        // On the screen and unseen, so that the first frame is drawn in a window that is there, and seen once it is.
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

    /// Closes a window of the app's own. What it shows is let go of before the window is, so that
    /// nothing reads what it showed.
    pub(super) fn close_tool_window(&mut self, window: WindowId) {
        self.destroy_popups_of(window);

        let Some(index) = self.live.iter().position(|w| w.id == window && !w.closed) else {
            return;
        };

        self.live[index].content = Box::new(Gone);

        flush_effects();

        self.live[index].closed = true;
        self.live[index].state.open.set(false);
        self.perf.remove_window(window.0);

        if !self.take_down(window) {
            // The render thread may still draw in it: it is left hidden to the end of the run.
            return;
        }

        let gone = self.live.remove(index);

        drop(gone);

        self.platform().destroy_window(window);
    }
}

/// Where a window is, to open the inspector there again.
fn place_of(window: &dyn elg_platform::Window) -> crate::inspector::Place {
    let (width, height) = window.pixel_size();
    let scale = window.scale();
    // A window that says no scale is taken as one of a point to a pixel.
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };

    crate::inspector::Place {
        position: window.position(),
        size: (width as f32 / scale, height as f32 / scale),
    }
}
