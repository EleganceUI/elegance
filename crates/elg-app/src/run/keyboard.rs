//! Which window of the app has the keyboard, among one that the system gave it and the popups near that.
//!
//! The system gives a popup nothing of the keyboard, so the app does. A menu, and what closes on a press outside, has the
//! keys for as long as it is open (`menus.rs`). What stays open leaves the window usable: one view has focus in the
//! window and in all of those near it, and it has the keys, wherever it is.

use super::*;

impl Run<'_> {
    /// Has only one view keep focus among those of a window and of what stays open near it: the one that got it last.
    /// Where none in the popups has it any more, it is back where it was in the window. Returns whether focus went from one
    /// window to another.
    pub(super) fn follow_focus(&mut self) -> bool {
        let windows: Vec<WindowId> = self
            .live
            .iter()
            .filter(|w| !w.closed && w.popup.is_none())
            .map(|w| w.id)
            .collect();
        let mut moved = false;

        for window in windows {
            let near = self.sharing_focus(window);

            if near.len() == 1 && !self.live[near[0]].focus_is_elsewhere {
                self.live[near[0]].had_focus = self.live[near[0]].content.has_focus();

                continue;
            }

            let has = |live: &Live| live.content.has_focus();
            let newest = near
                .iter()
                .rev()
                .find(|index| has(&self.live[**index]) && !self.live[**index].had_focus)
                .or_else(|| near.iter().find(|index| has(&self.live[**index])))
                .copied();

            match newest {
                Some(newest) => {
                    for index in near.iter().copied().filter(|index| *index != newest) {
                        if has(&self.live[index]) {
                            self.set_focus_elsewhere(index, true);
                            moved = true;
                        }
                    }

                    self.live[newest].focus_is_elsewhere = false;
                }
                // What is in front of a popup has the keys, and gives them back to that.
                None if self.is_covered_near(window) => {}
                None => {
                    if let Some(index) = self.live_index(window)
                        && self.live[index].focus_is_elsewhere
                    {
                        self.set_focus_elsewhere(index, false);
                        moved = true;
                    }
                }
            }

            for index in near {
                self.live[index].had_focus = self.live[index].content.has_focus();
            }
        }

        if moved {
            flush_effects();
        }

        moved
    }

    /// Before a press in a window, focus comes back to it from what stays open near it, for the press to say where in the
    /// window it goes.
    pub(super) fn focus_for_press(&mut self, window: WindowId, event: &InputEvent) {
        let is_press = matches!(
            event,
            InputEvent::PointerButton { pressed: true, source, .. } if *source != PointerSource::Touch
        );

        if !is_press || self.is_popup(window) {
            return;
        }

        if let Some(index) = self.focused_popup_near(window) {
            self.set_focus_elsewhere(index, true);
            self.follow_focus();
        }
    }

    /// Gives keys and text to what stays open near `window` where a view in that has focus. Returns whether it did.
    pub(super) fn key_for_popup(&mut self, window: WindowId, event: &InputEvent) -> bool {
        let is_typed = matches!(
            event,
            InputEvent::Key { .. } | InputEvent::TextCommit(_) | InputEvent::TextComposition { .. }
        );

        if !is_typed || self.is_popup(window) {
            return false;
        }

        self.follow_focus();

        match self.focused_popup_near(window) {
            Some(index) => {
                self.deliver_to(index, event);

                true
            }
            None => false,
        }
    }

    fn focused_popup_near(&self, window: WindowId) -> Option<usize> {
        self.sharing_focus(window).into_iter().find(|index| {
            let live = &self.live[*index];

            live.popup.is_some() && live.content.has_focus()
        })
    }

    /// `window`, and the popups near it that leave it usable.
    fn sharing_focus(&self, window: WindowId) -> Vec<usize> {
        self.live
            .iter()
            .enumerate()
            .filter(|(_, live)| !live.closed)
            .filter(|(_, live)| match &live.popup {
                Some(popup) => popup.shares_focus() && self.window_around(live.id) == window,
                None => live.id == window,
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn is_covered_near(&self, window: WindowId) -> bool {
        self.live.iter().any(|live| {
            !live.closed
                && live.popup.as_ref().is_some_and(|popup| popup.covered)
                && self.window_around(live.id) == window
        })
    }

    fn set_focus_elsewhere(&mut self, index: usize, elsewhere: bool) {
        let _defer = DeferEffects::new();
        let live = &mut self.live[index];

        run_app_code(AppCode::EventHandler, || {
            live.content.set_focus_elsewhere(elsewhere)
        });

        live.focus_is_elsewhere = elsewhere;
        live.dirty = true;
    }
}
