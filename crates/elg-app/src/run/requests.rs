//! What windows ask of the app: fullscreen, the pointer style, chrome, attention and text input.

use super::*;

impl Run<'_> {
    /// Gives the platform the requests to enter or leave fullscreen that windows were asked for, in
    /// the order they were made, however the windows are.
    pub(super) fn give_fullscreen_requests(&mut self) {
        elg_core::elg_zone!("fullscreen requests");

        let requests: Vec<(WindowId, Vec<bool>)> = self
            .live
            .iter()
            .filter(|w| !w.closed && w.popup.is_none())
            .map(|w| (w.id, w.state.fullscreen.take_requests()))
            .filter(|(_, requests)| !requests.is_empty())
            .collect();

        for (id, requests) in requests {
            let Some(window) = self.platform().window(id) else {
                continue;
            };

            for fullscreen in requests {
                window.request_fullscreen(fullscreen);
            }
        }

        self.give_titles();
        self.give_chrome_requests();
    }

    /// Gives the platform what windows were asked that their title bars do.
    /// The mouse pointer takes the shape of what is under it, after the frames, so that content that
    /// moved, came or went under a still pointer changes it too. The window that was made last is
    /// over the others, as a popup is over its window, and decides.
    pub(super) fn follow_pointer_style(&mut self) {
        elg_core::elg_zone!("pointer style");

        let wanted = (0..self.live.len())
            .rev()
            .filter(|index| !self.live[*index].closed)
            .find_map(|index| {
                self.cursor_of(index)
                    .map(|cursor| (self.pointer_window(self.live[index].id), cursor))
            });

        let Some((window, cursor)) = wanted else {
            return;
        };

        if self.cursor == Some((window, cursor)) {
            return;
        }

        self.cursor = Some((window, cursor));

        if let Some(window) = self.platform().window(window) {
            window.set_cursor(cursor);
        }
    }

    /// Gives the platform the drag areas of windows whose window system tracks them ahead of time.
    pub(super) fn sync_drag_areas(&mut self) {
        let modal = self.top_menu().is_some()
            || self.live.iter().any(|live| {
                !live.closed
                    && live
                        .popup
                        .as_ref()
                        .is_some_and(|popup| popup.dismiss.outside_click)
            });

        for index in 0..self.live.len() {
            if self.live[index].closed || self.live[index].popup.is_some() {
                continue;
            }

            let id = self.live[index].id;
            let uses_drag_areas = self
                .platform()
                .window(id)
                .is_some_and(|window| window.uses_drag_areas());

            if !uses_drag_areas {
                continue;
            }

            let areas = if modal
                || self.live[index].state.fullscreen.read()
                || self.inspector.is_picking(id)
            {
                Vec::new()
            } else {
                self.live[index].content.drag_areas()
            };

            if let Some(window) = self.platform().window(id) {
                window.set_drag_areas(&areas);
            }
        }
    }

    /// Gives the platform the titles that the app set.
    pub(super) fn give_titles(&mut self) {
        let titles: Vec<(WindowId, String)> = self
            .live
            .iter()
            .filter(|w| !w.closed && w.popup.is_none())
            .filter_map(|w| Some((w.id, w.state.title.borrow_mut().take()?)))
            .collect();

        for (id, title) in titles {
            if let Some(window) = self.platform().window(id) {
                window.set_title(&title);
            }
        }
    }

    pub(super) fn give_chrome_requests(&mut self) {
        let requests: Vec<(WindowId, Vec<ChromeRequest>)> = self
            .live
            .iter()
            .filter(|w| !w.closed && w.popup.is_none())
            .map(|w| (w.id, std::mem::take(&mut *w.state.chrome.borrow_mut())))
            .filter(|(_, requests)| !requests.is_empty())
            .collect();

        for (id, requests) in requests {
            let Some(window) = self.platform().window(id) else {
                continue;
            };

            for request in requests {
                match request {
                    ChromeRequest::Minimize => window.request_minimize(),
                    ChromeRequest::ToggleMaximize => window.request_toggle_maximize(),
                    ChromeRequest::Focus => window.focus(),
                }
            }
        }

        self.give_attention_request();
    }

    /// Gives the platform what the app asked of `request_attention`, through the first of its windows
    /// that is not a popup and has not closed.
    pub(super) fn give_attention_request(&mut self) {
        let Some(critical) = crate::attention::take() else {
            return;
        };
        let first = self
            .live
            .iter()
            .find(|w| !w.closed && w.popup.is_none())
            .map(|w| w.id);

        if let Some(window) = first.and_then(|id| self.platform().window(id)) {
            window.request_attention(critical);
        }
    }

    /// Gives the platform what windows were asked about text input, in the order it was asked.
    pub(super) fn give_text_input_requests(&mut self) {
        elg_core::elg_zone!("text input requests");

        let requests: Vec<(WindowId, Vec<TextInputRequest>)> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .map(|w| (w.id, w.state.text_input.take()))
            .filter(|(_, requests)| !requests.is_empty())
            .collect();

        for (id, requests) in requests {
            // A popup is never given the keyboard: what is typed in it is typed in the window it is
            // near, and where the text goes is told in that window's points.
            let (target, (shift_x, shift_y)) = self.text_input_target(id);
            for request in requests {
                match request {
                    TextInputRequest::Start { secure } => {
                        if let Some(live) = self.live.iter_mut().find(|w| w.id == id) {
                            live.text_input_active = true;
                        }
                        if let Some(window) = self.platform().window(target) {
                            window.start_text_input(secure);
                        }
                    }
                    TextInputRequest::Stop => {
                        if let Some(live) = self.live.iter_mut().find(|w| w.id == id) {
                            live.text_input_active = false;
                        }

                        self.stop_text_input_in(target);
                    }
                    TextInputRequest::Area { area, cursor } => {
                        if let Some(window) = self.platform().window(target) {
                            window.set_text_input_area(
                                (area.0 + shift_x, area.1 + shift_y, area.2, area.3),
                                cursor,
                            );
                        }
                    }
                }
            }
        }
    }

    /// Stops the text input of a window that has the keyboard for what ended it. It goes on where something else has it
    /// there: a sheet took it from what it is in front of, or a popup closed over a field that has the focus.
    pub(super) fn stop_text_input_in(&mut self, target: WindowId) {
        let goes_on = self
            .live
            .iter()
            .any(|w| !w.closed && w.text_input_active && self.text_input_target(w.id).0 == target);

        if !goes_on && let Some(window) = self.platform().window(target) {
            window.stop_text_input();
        }
    }

    /// The window that has the keyboard for `window`: it if it is not a popup, and else the window
    /// that the popup is near, and how far the popup's content is from that window's content.
    pub(super) fn text_input_target(&self, window: WindowId) -> (WindowId, (f32, f32)) {
        let mut at = window;
        let mut shift = (0.0, 0.0);

        while let Some(popup) = self
            .live
            .iter()
            .find(|w| w.id == at)
            .and_then(|w| w.popup.as_ref())
        {
            shift = (shift.0 + popup.frame.0, shift.1 + popup.frame.1);
            at = popup.parent;
        }

        (at, shift)
    }
}
