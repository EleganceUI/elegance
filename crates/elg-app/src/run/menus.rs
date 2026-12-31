//! The stack of modal menus.

use super::*;

impl Run<'_> {
    /// The menus at `from_level` and deeper close, deepest first, as the user closing them does. Those behind a sheet
    /// stay: what is done in front of it, or to the window, is not about them.
    pub(super) fn close_menus_from(&mut self, from_level: i32) {
        self.close_menus_that(|w| w.popup.as_ref().is_some_and(|p| p.level >= from_level));
    }

    /// The same for the menus that `closes` says.
    pub(super) fn close_menus_that(&mut self, closes: impl Fn(&Live) -> bool) {
        let mut menus: Vec<(i32, WindowId, OnClose)> = self
            .live
            .iter()
            .filter(|w| !w.closed && closes(w))
            .filter_map(|w| w.popup.as_ref().map(|popup| (w.id, popup)))
            .filter(|(_, popup)| popup.menu && !popup.covered)
            .map(|(id, popup)| (popup.level, id, popup.on_close.clone()))
            .collect();

        menus.sort_by_key(|(level, _, _)| std::cmp::Reverse(*level));

        for (_, id, on_close) in menus {
            run_app_code(AppCode::EventHandler, || on_close());

            if let Some(index) = self.live_index(id) {
                self.dismiss_popup(index);
            }
        }
    }

    /// The menu that has the keys: the deepest one that no sheet is in front of.
    pub(super) fn top_menu(&self) -> Option<usize> {
        self.live
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.closed)
            .filter_map(|(index, w)| {
                w.popup
                    .as_ref()
                    .filter(|p| !p.covered && (p.menu || p.dismiss.outside_click && !p.leaves_keys))
                    .map(|p| (index, p.level))
            })
            .max_by_key(|(_, level)| *level)
            .map(|(index, _)| index)
    }

    /// Whether something is open that takes the pointer from the windows: a menu or a popover that closes on a press
    /// outside, unless it leaves the keys to the window near it.
    pub(super) fn popups_take_pointer(&self) -> bool {
        self.live
            .iter()
            .filter(|w| !w.closed)
            .filter_map(|w| w.popup.as_ref())
            .any(|p| !p.covered && p.dismiss.outside_click && !p.leaves_keys)
    }

    /// What the user types and does while a menu is open belongs to the menus: keys and text go
    /// to the deepest one, Escape closes it, and Left closes a submenu, and what the pointer does
    /// in a window that is not a popup is not for what is under it, but that it left the window is.
    /// A popover that closes on a press outside takes the same. A menu that stays open on one has the
    /// keys and leaves the pointer to the window, and Escape closes what says so. What scrolls,
    /// pinches and turns closes nothing, and is for what is under the pointer. Returns whether it was
    /// taken.
    pub(super) fn menus_take(&mut self, window: WindowId, event: &InputEvent) -> bool {
        let Some(top) = self.top_menu() else {
            return false;
        };
        let in_popup = self.is_popup(window);

        match event {
            InputEvent::Key {
                pressed: true,
                key: elg_platform::Key::Escape,
                ..
            } => {
                let Some(popup) = self.live[top].popup.as_ref() else {
                    return false;
                };

                if popup.menu && popup.dismiss.escape {
                    let level = popup.level;

                    self.close_menus_from(level);
                } else if popup.dismiss.escape {
                    let on_close = popup.on_close.clone();

                    run_app_code(AppCode::EventHandler, || on_close());
                } else if !self.dismiss_popups(window, event) {
                    self.deliver_to(top, event);
                }

                true
            }
            InputEvent::Key {
                pressed: true,
                key: elg_platform::Key::Left,
                ..
            } if self.live[top]
                .popup
                .as_ref()
                .is_some_and(|popup| popup.menu && popup.level > 0) =>
            {
                let level = self.live[top].popup.as_ref().map_or(0, |popup| popup.level);

                self.close_menus_from(level);

                true
            }
            InputEvent::Key { .. }
            | InputEvent::TextCommit(_)
            | InputEvent::TextComposition { .. } => {
                let menus: Vec<WindowId> = self
                    .live
                    .iter()
                    .filter(|w| !w.closed && w.popup.as_ref().is_some_and(|p| p.menu && !p.covered))
                    .map(|w| w.id)
                    .collect();

                self.deliver_to(top, event);

                // The app did something else, and what was chosen from is not what it is about now. What it opened by
                // that is.
                if self.key_taken == KeyTaken::ByApp {
                    self.close_menus_that(|w| menus.contains(&w.id));
                }

                true
            }
            InputEvent::PointerMoved { .. } => !in_popup && self.popups_take_pointer(),
            // That the pointer left the window is told to the window under a popup as well: it is not the pointer's
            // doing there, and a view that is still hovered, or hovered again where the pointer was as the window
            // is laid out anew, is not what the user sees (the C++ original keeps the last place of the pointer and
            // has the view hovered from it, as the window is resized by its edge, which sends no pointer event).
            InputEvent::PointerLeft
            | InputEvent::PointerButton { .. }
            | InputEvent::PointerCancel { .. }
            | InputEvent::Scroll { .. }
            | InputEvent::Magnify { .. }
            | InputEvent::Rotate { .. }
            | InputEvent::Drop(_) => false,
        }
    }

    /// Gives an event to the content of a window, as it is given what the user does.
    pub(super) fn deliver_to(&mut self, index: usize, event: &InputEvent) {
        set_frame_time(seconds_now());

        let mut needs_frame = false;

        {
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];
            let handle = live.handle.clone();

            run_app_code(AppCode::EventHandler, || {
                needs_frame = live.content.input(&handle, event);
            });
        }

        self.note_key(index, event);
        flush_effects();

        if needs_frame {
            self.live[index].dirty = true;
        }
    }
}
