//! Which handlers the pointer is over, and the timers of hovering.

use super::*;

impl EventDispatcher {
    pub(super) fn hover_again(&mut self) -> bool {
        let mut redraw = false;

        if self.dropping.active {
            let before = self.dropping.target.as_ref().map(|(id, _)| *id);

            self.retarget_here();

            if self.dropping.target.as_ref().map(|(id, _)| *id) != before {
                redraw = true;
            }
        }

        if self.in_app_drag.is_some() {
            self.retarget_in_app_drag(self.last_location);
            redraw = true;
        }

        if !self.pointer_inside {
            return redraw;
        }

        let path = self.path_at(self.last_location);

        let in_press = self.in_press();

        redraw | self.update_hover(&path, in_press)
    }

    pub(super) fn update_hover(&mut self, path: &[EventTarget], in_press: bool) -> bool {
        let now = seconds_now();
        let path = &self.hoverable(path);

        for index in 0..self.hovers.len() {
            let over = path
                .iter()
                .any(|target| target.id() == self.hovers[index].target.id());

            self.hovers[index].over = over;
            self.hovers[index].ended &= over;
            self.schedule(index, now);
        }

        for target in path {
            if self
                .hovers
                .iter()
                .any(|hover| hover.target.id() == target.id())
            {
                continue;
            }

            self.hovers.push(Hover {
                target: target.clone(),
                over: true,
                reported: false,
                due: None,
                ended: false,
            });
            self.schedule(self.hovers.len() - 1, now);
        }

        // A handler that throws here ends the hover, as it does for a tick of its own.
        self.guarded(in_press, Self::tick_now)
    }

    /// Takes what the pointer is over now that a press has ended or gone to another view. That says nothing about whether
    /// the event was consumed.
    pub(super) fn hover_after_press(&mut self, path: &[EventTarget], in_press: bool) -> bool {
        let consumed = self.consumed;
        let redraw = self.update_hover(path, in_press);

        self.consumed |= consumed;

        redraw
    }

    /// What of `path` the pointer can be over. While a press lasts, that is what it began on and what is in the view
    /// that has it: what else it is carried over is not told.
    fn hoverable(&self, path: &[EventTarget]) -> Vec<EventTarget> {
        if !self.in_press() {
            return path.to_vec();
        }

        let captor = self.captured.as_ref().map(EventTarget::id);
        let mut in_captor = false;

        path.iter()
            .filter(|target| {
                in_captor |= Some(target.id()) == captor;

                in_captor || self.pressed_on.contains(&target.id())
            })
            .cloned()
            .collect()
    }

    /// Ends the hovers that a press ends.
    pub(super) fn end_hovers_on_press(&mut self) -> bool {
        let mut redraw = false;

        for index in 0..self.hovers.len() {
            if !self.fresh(&self.hovers[index].target).hover_ends_on_press() {
                continue;
            }

            self.hovers[index].ended = true;
            self.hovers[index].due = None;

            if std::mem::take(&mut self.hovers[index].reported) {
                redraw |= self.tell_hover(index, false);
            }
        }

        redraw
    }

    /// Plans telling the handler of a change, or cancels a plan that was undone, as when the
    /// pointer left before the delay to enter had passed.
    pub(super) fn schedule(&mut self, index: usize, now: f64) {
        let hover = &self.hovers[index];

        if hover.ended || hover.over == hover.reported {
            self.hovers[index].due = None;
        } else if hover.due.is_none() {
            let delay = self.fresh(&hover.target).hover_delay();
            let wait = if hover.over { delay.enter } else { delay.exit };

            self.hovers[index].due = Some(now + wait);
        }
    }

    pub(super) fn tick_now(&mut self) -> bool {
        let now = seconds_now();
        let mut redraw = self.expire_watchers() | self.sequence_is_due();

        // The pointer leaves from the innermost view out, and enters from the outermost in.
        for index in (0..self.hovers.len()).rev() {
            if self.hovers[index].due.is_some_and(|due| due <= now) && !self.hovers[index].over {
                self.hovers[index].reported = false;
                self.hovers[index].due = None;

                redraw |= self.tell_hover(index, false);
            }
        }

        for index in 0..self.hovers.len() {
            if self.hovers[index].due.is_some_and(|due| due <= now) && self.hovers[index].over {
                self.hovers[index].reported = true;
                self.hovers[index].due = None;

                redraw |= self.tell_hover(index, true);
            }
        }

        // What the pointer is off, and has nothing left to hear, is forgotten.
        self.hovers
            .retain(|hover| hover.over || hover.reported || hover.due.is_some());

        redraw
    }

    pub(super) fn tell_hover(&self, index: usize, inside: bool) -> bool {
        let target = self.fresh(&self.hovers[index].target);

        self.drawn(&target, target.hover(inside)).redraw
    }
}
