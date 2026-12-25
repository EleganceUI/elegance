//! Popups as windows of their own.

use super::*;

impl Run<'_> {
    /// Does what views asked of the host of popups: opens the windows, takes them away, and tells
    /// them where what they are near is.
    pub(super) fn process_popups(&mut self) {
        elg_core::elg_zone!("popups");

        self.check_focus();

        let parents: Vec<(WindowId, Vec<PopupOp>)> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .map(|w| (w.id, w.state.popups.take()))
            .filter(|(_, ops)| !ops.is_empty())
            .collect();

        for (parent, ops) in parents {
            for op in ops {
                match op {
                    PopupOp::Open { popup, request } => self.open_popup(parent, popup, *request),
                    PopupOp::Close(popup) => self.close_popup(parent, popup),
                    PopupOp::CloseMenus(level) => self.close_menus_from(level),
                    PopupOp::Move(popup, anchor) => {
                        if let Some(live) = self.popup_of(parent, popup)
                            && let Some(popup) = &mut live.popup
                            && popup.anchor != anchor
                        {
                            popup.anchor = anchor;
                            popup.stale = true;
                            live.dirty = true;
                        }
                    }
                }
            }
        }
    }

    pub(super) fn popup_of(&mut self, parent: WindowId, popup: u64) -> Option<&mut Live> {
        self.live.iter_mut().find(|w| {
            !w.closed
                && w.popup
                    .as_ref()
                    .is_some_and(|live| live.parent == parent && live.popup == popup)
        })
    }

    /// The window that `window` was opened from, through all popups in between: itself where it is no popup.
    fn window_around(&self, window: WindowId) -> WindowId {
        let mut around = window;

        while let Some(popup) = self
            .live
            .iter()
            .find(|live| live.id == around)
            .and_then(|live| live.popup.as_ref())
        {
            around = popup.parent;
        }

        around
    }

    /// Makes the window of a popup, puts it by what it is near, draws it and shows it.
    pub(super) fn open_popup(&mut self, parent: WindowId, popup: u64, request: PopupRequest) {
        // A menu opens over the menus beside it and below it, which close.
        if request.menu {
            self.close_menus_from(request.level);
        }

        let environment = request.environment.clone();
        let mut view = None;

        run_app_code(AppCode::Body, || {
            view = Some((request.content)(&environment));
        });

        let Some(view) = view else {
            run_app_code(AppCode::EventHandler, || (request.on_close)());

            return;
        };
        let mut content = ViewContent::new(view.padding(POPUP_MARGIN))
            .with_environment(environment)
            .transparent();

        // The windows of the tools are not the app's.
        if !self.inspector.is_tool(self.window_around(parent)) {
            content.attach_events(&self.app.events);
        }

        if request.menu {
            content = content.menu_navigation();
        }
        let desc = elg_platform::WindowDesc {
            title: String::new(),
            size: (1.0, 1.0),
            resizable: false,
            popup: Some(PopupSpec {
                parent,
                tooltip: request.tooltip,
            }),
            ..elg_platform::WindowDesc::default()
        };
        let live = PopupLive {
            since: request.since,
            covered: false,
            shown_in: ShownIn::Own,
            drawn: Drawn::default(),
            under: None,
            parent,
            popup,
            anchor: request.anchor,
            placement: request.placement,
            side: FloatingSide::default(),
            dismiss: request.dismiss,
            tooltip: request.tooltip,
            menu: request.menu,
            level: request.level,
            on_close: request.on_close.clone(),
            frame: (0.0, 0.0, 1.0, 1.0),
            stale: true,
        };

        let made = self.make_live(&desc, Box::new(content), Some(live));
        let Ok(index) = made else {
            run_app_code(AppCode::EventHandler, || (request.on_close)());

            return;
        };
        let id = self.live[index].id;
        let added = {
            let platform = self.platform.as_deref().expect("there");

            platform.window(id).and_then(|window| {
                // SAFETY: `Run::destroy_popup` removes the popup from the render thread (and
                // drains any held image) before destroying it, and `Run::teardown` leaks
                // `platform` if the render thread does not stop.
                unsafe {
                    self.backend
                        .as_mut()
                        .expect("the backend is there")
                        .add_window(render_id(id), window, true)
                        .ok()
                }
            })
        };

        let Some(command) = added else {
            self.live.remove(index);
            self.platform().destroy_window(id);
            run_app_code(AppCode::EventHandler, || (request.on_close)());

            return;
        };

        self.mailbox.post_command(command);

        set_frame_time(seconds_now());

        // On the screen and unseen, so that the first frame is drawn in a window that is there, and seen once it is.
        if let Some(window) = self.platform().window(id) {
            window.show_unseen();
        }

        self.post_frame(index);

        // Shown once its first frame is drawn, so that it does not appear blank.
        let last = self.live[index].last_frame;

        self.wait_render(last, self.app.first_frame_timeout.get());
        self.show_window(id);
    }

    /// Takes the window of a popup away, as its views asked.
    pub(super) fn close_popup(&mut self, parent: WindowId, popup: u64) {
        let Some(index) = self.live.iter().position(|w| {
            !w.closed
                && w.popup
                    .as_ref()
                    .is_some_and(|live| live.parent == parent && live.popup == popup)
        }) else {
            return;
        };

        self.destroy_popup(index);
    }

    /// Destroys a popup at once: it is removed from the render thread, which it is waited for.
    pub(super) fn destroy_popup(&mut self, index: usize) {
        let id = self.live[index].id;

        // What floats near it goes first.
        self.destroy_popups_of(id);

        let Some(index) = self.live.iter().position(|w| w.id == id) else {
            return;
        };

        // If this popup started platform IME on its parent window, stop it before closing.
        if self.live[index].text_input_active {
            self.live[index].text_input_active = false;
            let (target, _) = self.text_input_target(id);

            self.stop_text_input_in(target);
        }

        // Its parent may show it, and has to stop.
        if let Some(popup) = &self.live[index].popup
            && popup.shown_in != ShownIn::Own
        {
            let parent = popup.parent;

            self.mark_dirty(parent);
        }

        // Release view mount, reactive state, and presentation callbacks unconditionally so a
        // `take_down` timeout never leaks them.
        self.live[index].content = Box::new(Gone);

        flush_effects();

        self.live[index].closed = true;
        self.live[index].state.open.set(false);
        self.live[index].state.fullscreen.gone();
        self.live[index].state.facts.gone();
        self.live[index]
            .state
            .presentation
            .borrow_mut()
            .close(&mut self.closed_calls);

        self.perf.remove_window(id.0);

        if !self.take_down(id) {
            // The render thread may still draw in it: it is left hidden to the end of the run.
            return;
        }

        let gone = self.live.remove(index);

        drop(gone);

        self.platform().destroy_window(id);
    }

    /// The popups that float near a window go when it does: what asked for them is told they are
    /// closed, as the user's closing would.
    pub(super) fn destroy_popups_of(&mut self, window: WindowId) {
        loop {
            let Some(index) = self.live.iter().position(|w| {
                !w.closed && w.popup.as_ref().is_some_and(|popup| popup.parent == window)
            }) else {
                return;
            };

            let on_close = self.live[index].popup.as_ref().map(|p| p.on_close.clone());

            self.destroy_popup(index);

            if let Some(on_close) = on_close {
                run_app_code(AppCode::EventHandler, || on_close());
            }
        }
    }

    /// What floats near a window is put again by where the window is, as it moved or changed size.
    pub(super) fn replace_popups_of(&mut self, window: WindowId) {
        // Menus do not follow: they close, as they are the user's passing business. Those behind a sheet are a part of
        // the window for now, and follow as all that is behind it does.
        let moved_is_popup = self
            .live
            .iter()
            .any(|w| w.id == window && w.popup.is_some());
        let menus = self.live.iter().any(|w| {
            !w.closed
                && w.popup
                    .as_ref()
                    .is_some_and(|popup| popup.menu && popup.parent == window && !popup.covered)
        });

        // A popup that fits itself again moves and changes size without the menus closing.
        if menus && !moved_is_popup {
            self.close_menus_from(0);
        }

        for live in &mut self.live {
            if let Some(popup) = &mut live.popup
                && popup.parent == window
            {
                popup.stale = true;
                live.dirty = true;
            }
        }
    }

    /// Whether `candidate` is `ancestor` itself or a popup whose parent chain reaches `ancestor`.
    fn is_same_or_descendant_popup(&self, candidate: WindowId, ancestor: WindowId) -> bool {
        let mut current = candidate;

        for _ in 0..=self.live.len() {
            if current == ancestor {
                return true;
            }

            let Some(parent) = self
                .live
                .iter()
                .find(|w| w.id == current)
                .and_then(|w| w.popup.as_ref())
                .map(|p| p.parent)
            else {
                return false;
            };

            current = parent;
        }

        false
    }

    /// Whether a pointer press in `window` landed inside the transparent shadow margin around that
    /// popup's panel.
    fn press_in_popup_margin(&self, window: WindowId, event: &InputEvent) -> bool {
        let InputEvent::PointerButton { position, .. } = event else {
            return false;
        };
        let Some(popup) = self
            .live
            .iter()
            .find(|w| w.id == window)
            .and_then(|w| w.popup.as_ref())
        else {
            return false;
        };
        let (_, _, width, height) = popup.frame;

        position.0 < POPUP_MARGIN
            || position.1 < POPUP_MARGIN
            || position.0 > width - POPUP_MARGIN
            || position.1 > height - POPUP_MARGIN
    }

    /// A press anywhere outside a popup (or its descendant popups) closes the popups that a press
    /// outside closes, and Escape closes the newest one that Escape closes: a popup is never given
    /// the keyboard, so what is typed goes to the window near it.
    pub(super) fn dismiss_popups(&mut self, window: WindowId, event: &InputEvent) -> bool {
        let pressed = matches!(event, InputEvent::PointerButton { pressed: true, .. });
        let escape = matches!(
            event,
            InputEvent::Key {
                pressed: true,
                key: elg_platform::Key::Escape,
                ..
            }
        );

        if !pressed && !escape {
            return false;
        }

        let in_clicked_margin = pressed && self.press_in_popup_margin(window, event);
        let mut closing: Vec<Rc<dyn Fn()>> = Vec::new();

        for live in self.live.iter().rev() {
            let Some(popup) = live
                .popup
                .as_ref()
                .filter(|popup| !live.closed && !popup.covered)
            else {
                continue;
            };

            let wanted = if pressed {
                let inside_self_or_descendant =
                    self.is_same_or_descendant_popup(window, live.id) && !in_clicked_margin;

                !inside_self_or_descendant && popup.dismiss.outside_click
            } else {
                popup.parent == window && popup.dismiss.escape
            };

            if wanted {
                closing.push(popup.on_close.clone());

                // Escape closes one.
                if escape {
                    break;
                }
            }
        }

        let closed = !closing.is_empty();

        for on_close in closing {
            run_app_code(AppCode::EventHandler, || on_close());
        }

        closed
    }

    /// Measures the content of a popup, puts its window by what it is near within the display, and
    /// tells the platform where, if that changed.
    pub(super) fn fit_popup(&mut self, index: usize) {
        let Some(popup) = self.live[index].popup.as_ref() else {
            return;
        };
        let (parent, anchor, placement, mut side, stale, frame) = (
            popup.parent,
            popup.anchor,
            popup.placement,
            popup.side,
            popup.stale,
            popup.frame,
        );
        let area = self
            .platform()
            .usable_area(parent)
            .map_or(Rect::new(-1.0e6, -1.0e6, 2.0e6, 2.0e6), |(x, y, w, h)| {
                Rect::new(x, y, w, h)
            });
        let fonts = self.app.fonts.borrow().clone();
        let handle = self.live[index].handle.clone();
        let mut size = None;

        {
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];

            run_app_code(AppCode::Body, || {
                size = live.content.natural_size(fonts.clone(), &handle, None);

                // Too big for the display: measured again with the room that it has.
                let room = Size::new(
                    area.width + 2.0 * POPUP_MARGIN,
                    area.height + 2.0 * POPUP_MARGIN,
                );

                if size.is_some_and(|size| size.width > room.width || size.height > room.height) {
                    size = live
                        .content
                        .natural_size(fonts.clone(), &handle, Some(room));
                }
            });
        }

        let Some(size) = size else {
            return;
        };

        let panel = Size::new(
            (size.width - 2.0 * POPUP_MARGIN).max(0.0),
            (size.height - 2.0 * POPUP_MARGIN).max(0.0),
        );
        let origin = side.place(panel, anchor, &placement, area);
        let wanted = (
            origin.x - POPUP_MARGIN,
            origin.y - POPUP_MARGIN,
            size.width,
            size.height,
        );

        if let Some(popup) = &mut self.live[index].popup {
            popup.side = side;
        }

        if !stale && wanted == frame {
            return;
        }

        let id = self.live[index].id;

        if let Some(popup) = &mut self.live[index].popup {
            popup.frame = wanted;
            popup.stale = false;
        }

        self.platform().set_popup_frame(id, wanted);
    }
}
