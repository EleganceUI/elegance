//! Posting frames to the render thread, and what comes back of them.

use super::*;

/// How long the refresh rate of a window's screen is taken to be what it was last said to be, in
/// seconds.
const REFRESH_ASK_INTERVAL: f64 = 1.0;

impl Run<'_> {
    /// Builds the frame of a window and posts it.
    pub(super) fn post_frame(&mut self, index: usize) {
        let id = self.live[index].id;

        // What a frame is asked for is cleared first, so that building it can ask again.
        self.live[index].dirty = false;
        self.live[index].state.frame_requested.set(false);

        if self.live[index].popup.is_some() {
            self.fit_popup(index);
        }

        let Some(request) = self.request_for(index, id) else {
            return;
        };

        self.tell_refresh_rate(index, id);
        self.live[index].last_built = Some(seconds_now());

        let mut built: Option<Built> = None;
        let started = seconds_now();

        {
            elg_core::elg_zone!("build frame");

            // Effects written to while a frame is built wait until it is built.
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];

            run_app_code(AppCode::Body, || {
                built = Some(live.content.build(&request));
            });
        }

        let build_seconds = seconds_now() - started;

        let Some(mut built) = built else {
            // The content threw: no frame this time, and it is asked again when it is next needed.
            return;
        };

        // What the inspector says of the frame, and what it marks in it.
        {
            elg_core::elg_zone!("inspector marks");

            self.inspector
                .on_target_frame(id, &mut built.scene, build_seconds, seconds_now());
        }

        // The overlay of frame times is drawn over the rest, after the inspector's marks.
        let now = seconds_now();

        let refresh_only = self.perf.take_refresh_only(render_id(id).0);
        let since = self.live[index].event_since.take();

        self.perf.note_built(render_id(id).0, build_seconds, now);

        // Not over a popup, which is small and is not the window.
        if self.perf.enabled() && self.live[index].popup.is_none() {
            let fonts = self.app.fonts.borrow().clone();
            let hertz = self.live[index]
                .refresh_told
                .map_or(60.0, |milli| milli as f32 / 1000.0);
            let commands =
                self.perf
                    .commands(render_id(id).0, fonts.as_ref(), request.scale, hertz, now);

            built.scene.commands.extend(commands);
        }

        let live = &mut self.live[index];

        live.animating = built.animating;

        let mut frame = WindowFrame::new(
            render_id(id),
            request.pixel_size,
            request.scale,
            Arc::new(built.scene),
        );

        frame.show_again = std::mem::take(&mut live.exposed);

        elg_core::elg_zone!("post the frame");

        live.frame_before = live.last_frame;
        live.last_frame = self.mailbox.post_frame(frame);

        // Answered, or replaced by a newer frame that is answered, within a few frames.
        live.posted_sizes
            .push_back((live.last_frame, request.pixel_size));

        while live.posted_sizes.len() > 64 {
            live.posted_sizes.pop_front();
        }

        self.perf
            .note_posted(render_id(id).0, live.last_frame, refresh_only, since);

        live.state.presentation.borrow_mut().posted(live.last_frame);

        self.posted_a_frame = true;
    }

    /// Tells the render thread how often the screen of the window refreshes, when that has changed, so
    /// that it paces the frames of a window being resized.
    ///
    /// The screen is asked at most once in `REFRESH_ASK_INTERVAL`, not for each frame: what it says
    /// changes only when the window goes to another screen or the screen changes its mode, and asking
    /// can cost (on Windows it reads the display's settings). A time and no event, as a window that
    /// goes to another screen is not told on every system (Wayland says nothing of it).
    fn tell_refresh_rate(&mut self, index: usize, id: WindowId) {
        elg_core::elg_zone!("refresh rate");

        let now = seconds_now();
        let asked = self.live[index].refresh_asked;

        if asked.is_some_and(|asked| now - asked < REFRESH_ASK_INTERVAL) {
            return;
        }

        self.live[index].refresh_asked = Some(now);

        let rate = self
            .platform()
            .window(id)
            .and_then(|window| window.refresh_millihertz());

        if rate.is_none() || rate == self.live[index].refresh_told {
            return;
        }

        self.live[index].refresh_told = rate;

        if let Some(millihertz) = rate {
            self.mailbox.post_command(RenderCommand::SetRefreshRate {
                window: render_id(id),
                millihertz,
            });
        }
    }

    pub(super) fn request_for(&mut self, index: usize, id: WindowId) -> Option<FrameRequest> {
        elg_core::elg_zone!("frame request");

        let (pixel_size, scale, dark_mode) = {
            let window = self.platform().window(id)?;

            (window.pixel_size(), window.scale(), window.dark_mode())
        };

        let scale = if scale > 0.0 { scale } else { 1.0 };

        // A popup is drawn at the size it was put at, whether the window system has made it that
        // size yet or not.
        let pixel_size = match &self.live[index].popup {
            Some(popup) => (
                (popup.frame.2 * scale - 0.01).ceil().max(1.0) as u32,
                (popup.frame.3 * scale - 0.01).ceil().max(1.0) as u32,
            ),
            None => pixel_size,
        };

        Some(FrameRequest {
            window: self.live[index].handle.clone(),
            size: Size::new(pixel_size.0 as f32 / scale, pixel_size.1 as f32 / scale),
            scale,
            pixel_size,
            time: seconds_now(),
            fonts: self.app.fonts.borrow().clone(),
            dark_mode,
            fewer_effects: self
                .thread
                .as_ref()
                .and_then(RenderThread::effects)
                .is_some_and(|effects| effects == elg_render::gpu::Effects::Fewer),
            max_texture_side: self
                .thread
                .as_ref()
                .and_then(RenderThread::max_texture_side),
            see_through: self.live[index].draws_clear,
            background: self.live[index].background,
            opacity: self.live[index].opacity,
        })
    }

    /// Hands what the render thread reported to the windows' callbacks.
    pub(super) fn collect_results(&mut self) {
        elg_core::elg_zone!("collect render results");

        let waiting = self
            .live
            .iter()
            .any(|w| w.state.presentation.borrow().waiting());

        let mut results = Vec::new();

        self.mailbox.take_results(&mut results, waiting);

        for result in results {
            let index = self
                .live
                .iter()
                .position(|w| render_id(w.id) == result.window);
            let posted = index.and_then(|index| self.posted_size(index, result.sequence));

            if result.outcome == elg_render::FrameOutcome::Presented
                && let (Some(index), Some(posted)) = (index, posted)
            {
                self.note_size_behind(index, posted);
            }

            let window = index.map(|index| &self.live[index]);

            if result.outcome == elg_render::FrameOutcome::Presented {
                self.perf.note_shown(
                    result.window.0,
                    result.sequence,
                    result.timings,
                    seconds_now(),
                );
            }

            if let Some(window) = window {
                window
                    .state
                    .presentation
                    .borrow_mut()
                    .resulted(result.sequence, result.outcome);
            }
        }
    }

    /// The size, in pixels, of the frame `sequence` of the window at `index`, if it is known; the sizes of
    /// that frame and of those posted before it are forgotten, as their answers are given.
    fn posted_size(&mut self, index: usize, sequence: u64) -> Option<(u32, u32)> {
        let sizes = &mut self.live[index].posted_sizes;
        let mut found = None;

        while let Some(&(posted, size)) = sizes.front() {
            if posted > sequence {
                break;
            }

            sizes.pop_front();

            if posted == sequence {
                found = Some(size);
            }
        }

        found
    }

    /// An image of `posted` pixels was shown in the window at `index`: says how far that is behind the size the
    /// window has now. The window system stretches an image that is not the size of the window until one is, so
    /// this is what it had to stretch by, as far as this thread knows the size. A popup is drawn at the size it
    /// is put at and not at the size the window has yet, so it is not measured.
    fn note_size_behind(&mut self, index: usize, posted: (u32, u32)) {
        let live = &self.live[index];

        if live.popup.is_some() {
            return;
        }

        let Some(window) = self
            .platform
            .as_deref()
            .and_then(|platform| platform.window(live.id))
        else {
            return;
        };
        let behind = size_behind(posted, window.pixel_size());

        self.perf.note_size_behind(render_id(live.id).0, behind);

        // A plot counts each time it is made: the count is of the images shown behind the window.
        if behind > 0 {
            elg_core::profile::plot(
                "frame size behind the window (pixels, shown as ms)",
                i64::from(behind) * 1000,
            );
        }
    }

    /// Shows or hides the overlay in every window: each is drawn again to have it, or lose it.
    pub(super) fn toggle_perf_overlay(&mut self) {
        self.perf.toggle(seconds_now());
        self.perf
            .set_adapter(self.thread.as_ref().and_then(|thread| thread.adapter()));

        for window in &self.live {
            window.state.frame_requested.set(true);
        }
    }

    /// Draws every window again when the overlay has new numbers for them.
    pub(super) fn tick_perf_overlay(&mut self) {
        if self.perf.tick(seconds_now()) {
            for window in &self.live {
                // A window that has nothing else to do is drawn again only for the numbers.
                let idle =
                    !window.dirty && !window.animating && !window.state.frame_requested.get();

                if idle {
                    self.perf.mark_refresh_only(render_id(window.id).0);
                }

                window.state.frame_requested.set(true);
            }
        }
    }

    /// Whether a callback can be called, or one asked from a callback waits for a turn of its own.
    pub(super) fn presented_pending(&self) -> bool {
        !self.closed_calls.is_empty()
            || self.live.iter().any(|w| {
                let presentation = w.state.presentation.borrow();

                presentation.ready() || presentation.deferred()
            })
    }

    /// Calls the callbacks that have an answer, those of closed windows first. `closed_only`: only
    /// those, as the run ends.
    pub(super) fn run_presented(&mut self, closed_only: bool) -> bool {
        let mut calls = std::mem::take(&mut self.closed_calls);

        if !closed_only {
            for window in &self.live {
                window
                    .state
                    .presentation
                    .borrow_mut()
                    .take_ready(&mut calls);
            }
        }

        let any = !calls.is_empty();

        call_presented(&mut calls);

        any
    }

    pub(super) fn handle_errors(&mut self) {
        elg_core::elg_zone!("handle errors");

        let slot = self.app.error_handler.clone();

        let ended = handle_app_errors(&mut |exception, code| {
            // Taken out while it runs, so that it can set another handler.
            let Some(mut handler) = slot.borrow_mut().take() else {
                return ErrorAction::Resume;
            };

            let answer = handler(&AppError::of(exception, code));

            let replaced = slot.borrow().is_some();

            if !replaced {
                *slot.borrow_mut() = Some(handler);
            }

            answer
        });

        if let Some(error) = ended
            && self.exit_error.is_none()
        {
            self.exit_error = Some(error);
            self.quit = true;
        }
    }
}

/// How many pixels, along the side that is further off, an image of `frame` size is from a window of `window` size.
fn size_behind(frame: (u32, u32), window: (u32, u32)) -> u32 {
    frame.0.abs_diff(window.0).max(frame.1.abs_diff(window.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_of_the_windows_size_is_not_behind_and_one_of_another_size_is_by_the_larger_difference()
     {
        assert_eq!(size_behind((300, 200), (300, 200)), 0);
        assert_eq!(size_behind((300, 200), (303, 200)), 3);
        assert_eq!(size_behind((300, 200), (300, 190)), 10);
        // Along both sides: the larger. Smaller or larger than the window alike.
        assert_eq!(size_behind((300, 200), (296, 215)), 15);
        assert_eq!(size_behind((0, 0), (u32::MAX, 1)), u32::MAX);
    }
}
