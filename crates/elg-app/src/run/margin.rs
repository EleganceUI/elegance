//! The room around the panel of a popup, which its window has for the shadow. The window system gives what the pointer
//! does there to the window of the popup, also where nothing is seen of it: it is for what is behind.

use super::*;

/// Where the pointer is, for an event that says so.
fn position_of(event: &mut InputEvent) -> Option<&mut (f32, f32)> {
    match event {
        InputEvent::PointerMoved { position, .. }
        | InputEvent::PointerButton { position, .. }
        | InputEvent::PointerCancel { position, .. }
        | InputEvent::Scroll { position, .. }
        | InputEvent::Magnify { position, .. }
        | InputEvent::Rotate { position, .. } => Some(position),
        _ => None,
    }
}

/// Whether `at`, in the points of a popup, is in the room around its panel.
pub(super) fn is_in_margin(popup: &PopupLive, at: (f32, f32)) -> bool {
    let (_, _, width, height) = popup.frame;

    at.0 < POPUP_MARGIN
        || at.1 < POPUP_MARGIN
        || at.0 > width - POPUP_MARGIN
        || at.1 > height - POPUP_MARGIN
}

impl Run<'_> {
    /// The window that an event which the system gave to `window` is for, and the event in the points of that. None where
    /// it is for nobody.
    pub(super) fn through_margins(
        &mut self,
        window: WindowId,
        event: InputEvent,
    ) -> Option<(WindowId, InputEvent)> {
        // The pointer went from the window into the room around a popup, or came back, and the two windows can say so in
        // either order.
        let mut popups = self.live.iter_mut().filter_map(|live| {
            live.popup
                .as_mut()
                .filter(|popup| popup.shows_pointer_of(window))
        });

        match event {
            InputEvent::PointerLeft => {
                if popups.next().is_some() || self.opened_over_pointer(window) {
                    return None;
                }
            }
            InputEvent::PointerMoved { .. } => popups.for_each(|popup| popup.gave_behind = false),
            _ => {}
        }

        Some(self.pass_behind(window, event))
    }

    /// Whether a popup opened, or moved, so that the room around its panel is over the pointer, which is still in
    /// `window`: the system says at once that the pointer left that, and it did not for what is seen. Where a press
    /// outside of one of the popups there closes it, nothing behind it is hovered.
    fn opened_over_pointer(&mut self, window: WindowId) -> bool {
        let at = self
            .live_index(window)
            .and_then(|index| self.live[index].pointer);
        let Some(at) = at else {
            return false;
        };
        let mut over: Vec<_> = self
            .live
            .iter_mut()
            .filter(|live| !live.closed)
            .filter_map(|live| live.popup.as_mut())
            .filter(|popup| popup.parent == window && !popup.covered && popup.holds(at))
            .collect();
        let is_behind = !over.is_empty()
            && over.iter().all(|popup| {
                let at = (at.0 - popup.frame.0, at.1 - popup.frame.1);

                !popup.dismiss.outside_click && is_in_margin(popup, at)
            });

        if is_behind && let Some(popup) = over.last_mut() {
            popup.gave_behind = true;
        }

        is_behind
    }

    /// The window that an event of `window` is for, behind the room around the panel of a popup, and the event in the
    /// points of that.
    fn pass_behind(
        &mut self,
        mut window: WindowId,
        mut event: InputEvent,
    ) -> (WindowId, InputEvent) {
        while let Some((behind, corner)) = self.behind_margin(window, &mut event) {
            if let Some(position) = position_of(&mut event) {
                *position = (position.0 + corner.0, position.1 + corner.1);
            }

            // What is seen there is seen through the room around this popup, and not through that of the one that the
            // pointer comes from, whose window can say later that it left.
            if matches!(event, InputEvent::PointerMoved { .. }) {
                self.live
                    .iter_mut()
                    .filter(|live| live.id != window)
                    .filter_map(|live| live.popup.as_mut())
                    .filter(|popup| popup.shows_pointer_of(behind))
                    .for_each(|popup| popup.gave_behind = false);
            }

            window = behind;
        }

        (window, event)
    }

    /// The window behind the popup `window`, and where the corner of the popup is in it, if `event` is for that. The one
    /// of the two that the pointer went away from is told.
    fn behind_margin(
        &mut self,
        window: WindowId,
        event: &mut InputEvent,
    ) -> Option<(WindowId, (f32, f32))> {
        let index = self.live_index(window)?;
        let popup = self.live[index].popup.as_ref()?;
        let (parent, frame, gave_behind, held) = (
            popup.parent,
            popup.frame,
            popup.gave_behind,
            popup.press_behind,
        );

        if popup.covered && held != Some(true) {
            return None;
        }

        // While a menu is open, or what else a press outside closes, what the pointer does in a window that is not a popup
        // hovers nothing.
        let hovers = gave_behind || self.top_menu().is_none() || self.is_popup(parent);
        let left = matches!(event, InputEvent::PointerLeft);
        let is_behind = if left {
            gave_behind
        } else {
            let at = *position_of(event)?;

            // A press goes on where it began.
            held.unwrap_or_else(|| {
                is_in_margin(popup, at) && self.is_inside(parent, (at.0 + frame.0, at.1 + frame.1))
            })
        };

        if let Some(popup) = &mut self.live[index].popup {
            popup.gave_behind = is_behind && !left && hovers;

            match event {
                InputEvent::PointerButton { pressed: true, .. } => {
                    popup.press_behind = Some(is_behind);
                }
                InputEvent::PointerButton { pressed: false, .. }
                | InputEvent::PointerCancel { .. } => popup.press_behind = None,
                _ => {}
            }
        }

        if !left && is_behind != gave_behind {
            if !is_behind {
                self.pointer_left(parent);
            } else if self.live[index].pointer.take().is_some() {
                self.deliver_to(index, &InputEvent::PointerLeft);
            }
        }

        is_behind.then_some((parent, (frame.0, frame.1)))
    }

    /// The pointer went from what is behind the room around a popup, in `window`, onto its panel.
    fn pointer_left(&mut self, window: WindowId) {
        let (window, event) = self.pass_behind(window, InputEvent::PointerLeft);

        self.deliver_input(window, event);
    }

    pub(super) fn is_popup(&self, window: WindowId) -> bool {
        self.live
            .iter()
            .any(|live| live.id == window && live.popup.is_some())
    }

    /// Whether `at`, in the points of `window`, is in it.
    fn is_inside(&self, window: WindowId, at: (f32, f32)) -> bool {
        let Some(live) = self.live.iter().find(|live| live.id == window) else {
            return false;
        };
        let size = match &live.popup {
            Some(popup) => Some((popup.frame.2, popup.frame.3)),
            None => self.size_of(window),
        };

        size.is_some_and(|(width, height)| {
            at.0 >= 0.0 && at.1 >= 0.0 && at.0 <= width && at.1 <= height
        })
    }

    /// The window that the pointer is in for the system, where what is under it is in `window`: a popup, where that is
    /// seen through the room around its panel.
    pub(super) fn pointer_window(&self, window: WindowId) -> WindowId {
        self.live
            .iter()
            .find(|live| {
                !live.closed
                    && live
                        .popup
                        .as_ref()
                        .is_some_and(|popup| popup.shows_pointer_of(window))
            })
            .map_or(window, |live| self.pointer_window(live.id))
    }
}
