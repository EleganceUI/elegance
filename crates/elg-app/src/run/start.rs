//! Starting the windows of the app.

use super::*;

impl Run<'_> {
    /// Makes a window and its place in the run, as the platform makes it hidden.
    pub(super) fn make_live(
        &mut self,
        desc: &elg_platform::WindowDesc,
        content: Box<dyn WindowContent>,
        popup: Option<PopupLive>,
    ) -> Result<usize, Error> {
        self.make_live_with_state(desc, content, popup, None)
    }

    /// Like [`make_live`](Self::make_live), reusing a pre-allocated [`WindowState`] when a handle
    /// was already returned to the app before the platform window was created.
    pub(super) fn make_live_with_state(
        &mut self,
        desc: &elg_platform::WindowDesc,
        content: Box<dyn WindowContent>,
        popup: Option<PopupLive>,
        existing_state: Option<Rc<WindowState>>,
    ) -> Result<usize, Error> {
        let id = self.platform().create_window(desc)?;
        let popup_made = popup.is_some();
        let clipboard = self.platform().clipboard();
        let state = match existing_state {
            Some(state) => {
                *state.clipboard.borrow_mut() = clipboard;
                state.open.set(true);
                state
            }
            None => Rc::new(WindowState::new(desc.title_bar, true, clipboard)),
        };

        // What floats in a popup is a popup of it, as with a submenu.
        state
            .popups
            .set_supported(self.platform().supports_popups());
        #[cfg(feature = "webview")]
        if !popup_made {
            *state.webview_backend.borrow_mut() = self.platform().webview_backend(id);
        }
        state.facts.set_current_monitor(
            self.platform()
                .window(id)
                .and_then(|window| window.current_monitor()),
        );
        state.facts.set_position(
            self.platform()
                .window(id)
                .and_then(|window| window.position()),
        );
        state.facts.set_native(
            self.platform()
                .window(id)
                .and_then(|window| window.native_handles()),
        );

        // Each turn asks for them again, but the first frame is drawn before one ends.
        if desc.title_bar == elg_platform::TitleBar::Integrated
            && let Some(window) = self.platform().window(id)
        {
            state.facts.set_controls(window.system_controls_frame());
        }

        let monitors = self.platform().monitors();
        self.app.shared.set_monitors(monitors);

        let first_size = self.platform().window(id).map(|window| window.pixel_size());

        // The window system's clock paces the window where it has one and the app was asked to use it.
        let display_clock = self.app.frame_clock.get() == crate::FrameClock::Display
            && self
                .platform()
                .window(id)
                .is_some_and(|window| window.has_frame_clock());

        self.live.push(Live {
            id,
            content,
            handle: WindowHandle::of(state.clone()),
            state,
            dirty: true,
            exposed: false,
            animating: false,
            last_frame: 0,
            frame_before: 0,
            refresh_told: None,
            refresh_asked: None,
            posted_sizes: std::collections::VecDeque::new(),
            sizes: first_size
                .map(|size| (seconds_now(), size))
                .into_iter()
                .collect(),
            last_built: None,
            event_since: None,
            closed: false,
            title: desc.title.clone(),
            access_active: false,
            access_next: 0.0,
            access_stale: false,
            access_given: None,
            popup,
            swallowing_press: None,
            focused: false,
            had_focus: false,
            focus_is_elsewhere: false,
            see_through: desc.transparent || popup_made,
            draws_clear: desc.transparent || popup_made,
            background: None,
            background_told: None,
            opacity: 1.0,
            frame: CustomFrame::new(desc.title_bar, desc.resizable, elg_core::Os::current()),
            pointer: None,
            layout_animation: None,
            display_clock,
            native_menus: false,
            gate: gate::FrameGate::default(),
            clock_told: false,
            hand_over_told: false,
            last_presented_size: None,
            unpresented_gate_frame: None,
            text_input_active: false,
        });

        Ok(self.live.len() - 1)
    }

    /// Opens the windows, starts the render thread, and draws and shows the first frames.
    pub(super) fn start(&mut self, pending: Vec<PendingWindow>) -> Result<(), Error> {
        let native_menus = self
            .platform
            .as_deref()
            .is_some_and(|platform| platform.shows_menus());

        {
            elg_core::elg_zone!("create windows");

            for PendingWindow { desc, mut content } in pending {
                // The app's menus are a bar in the window where the system shows none, or where the app wants that.
                content.attach_events(&self.app.events);
                content.attach_deep_links(&self.app.deep_links);
                let bar = &self.app.menu_bar;

                content.attach_menu_bar(bar, &self.app.handle(), bar.is_in_window(native_menus));

                let index = self.make_live(&desc.for_platform(), content, None)?;

                self.live[index].native_menus = native_menus;

                self.live[index].background = desc.background;
                self.live[index].draws_clear = desc.transparent;
                self.live[index].opacity = desc.opacity;
            }
        }

        // Before the first frames: a bar that a window is given takes its height from the content (Windows).
        self.sync_menus();

        let first = self.live[0].id;
        let mailbox = self.mailbox.clone();

        let started = {
            elg_core::elg_zone!("start render thread");

            let platform = self.platform.as_deref().expect("there");
            let window = platform
                .window(first)
                .ok_or_else(|| Error::new(ErrorKind::Platform, "the first window is not there"))?;
            let see_through = self.live[0].see_through;

            // SAFETY: `Run` destroys windows only after the render thread has removed them (and
            // dropped any held images) and stopped, and leaks `platform` if stopping fails or if
            // `start` returns `window_in_use == true`.
            unsafe {
                self.backend.as_mut().expect("the backend is there").start(
                    mailbox,
                    (render_id(first), window),
                    see_through,
                )
            }
        };

        let thread = match started {
            Ok(thread) => thread,
            Err(err) => {
                if err.window_in_use {
                    self.window_in_use = true;
                }

                return Err(err.into_error());
            }
        };

        self.thread = Some(thread);

        // What the renderer draws glyphs with is what text was laid out with.
        if let Some(fonts) = self.app.fonts.borrow().as_ref() {
            self.mailbox
                .post_command(RenderCommand::SetFonts(fonts.library().clone()));
        }

        // The fields of glyphs that an earlier run made are read from the disk, and what this run makes is kept
        // for the next: a system with no cache folder has none, and a page gives one it keeps in memory.
        let given = self.app.glyph_cache.borrow_mut().take();

        if let Some(cache) = given.or_else(elg_text::GlyphCache::from_environment) {
            self.mailbox
                .post_command(RenderCommand::SetGlyphCache(Some(cache)));
        }

        // The pipelines that an earlier run compiled are read from the disk too, before the first frame makes
        // any: compiling the shaders of the renderer takes a second on some systems.
        let pipelines = elg_render::gpu::PipelineCacheSettings::from_environment();

        if pipelines.folder.is_some() {
            self.mailbox
                .post_command(RenderCommand::SetPipelineCache(pipelines));
        }

        for index in 1..self.live.len() {
            let id = self.live[index].id;
            let command = {
                let platform = self.platform.as_deref().expect("there");
                let window = platform
                    .window(id)
                    .ok_or_else(|| Error::new(ErrorKind::Platform, "a window is not there"))?;

                // SAFETY: `Run` destroys this window only after `RemoveWindow` completes and the
                // render thread stops, or leaks `platform` on timeout.
                unsafe {
                    self.backend
                        .as_mut()
                        .expect("the backend is there")
                        .add_window(render_id(id), window, self.live[index].see_through)?
                }
            };

            self.mailbox.post_command(command);
        }

        // On the screen and unseen, so that the first frames are drawn in windows that are there.
        self.show_all_unseen();

        set_frame_time(seconds_now());

        {
            // What moved in the layout of these frames moves in the animation of the last change.
            let _animated = LayoutAnimationScope::new(take_flush_animation());

            for index in 0..self.live.len() {
                self.post_frame(index);
            }
        }

        // Windows are shown once their first frame is ready, so that none appears blank.
        let last = self.live.iter().map(|w| w.last_frame).max().unwrap_or(0);

        {
            elg_core::elg_zone!("wait first frame");

            self.wait_render(last, self.app.first_frame_timeout.get());
        }
        self.collect_results();
        {
            elg_core::elg_zone!("show windows");

            self.show_all();
        }

        // Starting is a turn of its own: what the first frames' content asked is settled.
        self.settle();

        Ok(())
    }

    pub(super) fn show_all_unseen(&mut self) {
        let ids: Vec<WindowId> = self.live.iter().map(|w| w.id).collect();

        for id in ids {
            if let Some(window) = self.platform().window(id) {
                window.show_unseen();
            }
        }
    }

    pub(super) fn show_all(&mut self) {
        let ids: Vec<WindowId> = self.live.iter().map(|w| w.id).collect();

        for id in ids {
            self.show_window(id);
        }
    }
}
