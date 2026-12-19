//! The gate of a window that the window system's clock paces.
//!
//! A window that has a clock of its own (a Wayland compositor's frame callbacks) builds one frame for each tick
//! of it, from the newest state, so that what is shown is as young as it can be and nothing waits for a timer
//! that would beat against the refresh of the screen. Posting a frame closes the gate; the next frame is not built
//! until the first of:
//!
//! 1. the tick (`Event::FrameDue`): the frame was shown and the display is ready for the next;
//! 2. the answer of the render thread that the frame was not presented (nothing changed, or the window is hidden):
//!    there is no tick to come for it;
//! 3. the timeout: a tick that is lost, or never sent, must not leave a window with no frames.

/// How long a window waits for the tick of its clock before it builds again. The C++ original waits as long for the
/// present of a frame (`kPresentTimeout`).
pub(crate) const GATE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(100);

/// Whether a frame of a window may be built, and until when it may not.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct FrameGate {
    /// When, on the clock of `seconds_now`, the gate was closed; none while it is open.
    closed_at: Option<f64>,
}

impl FrameGate {
    /// A frame was posted: no other is built until the display says it is ready, or the time is up.
    pub(super) fn close(&mut self, now: f64) {
        self.closed_at = Some(now);
    }

    /// Whether a frame was posted and its tick, or the word that it was not presented, is waited for.
    pub(super) fn is_closed(&self) -> bool {
        self.closed_at.is_some()
    }

    /// The display is ready, or nothing was presented and no tick will come.
    pub(super) fn open(&mut self) {
        self.closed_at = None;
    }

    /// When a frame may be built, if it may not be now; none when it may. `timeout` is in seconds.
    pub(super) fn held_until(&self, now: f64, timeout: f64) -> Option<f64> {
        let due = self.closed_at? + timeout;

        (due > now).then_some(due)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMEOUT: f64 = 0.1;

    #[test]
    fn a_gate_that_was_not_closed_lets_a_frame_through() {
        assert_eq!(FrameGate::default().held_until(5.0, TIMEOUT), None);
    }

    #[test]
    fn a_closed_gate_holds_until_the_time_is_up_and_then_lets_a_frame_through() {
        let mut gate = FrameGate::default();

        gate.close(5.0);

        assert_eq!(gate.held_until(5.0, TIMEOUT), Some(5.0 + TIMEOUT));
        assert_eq!(gate.held_until(5.05, TIMEOUT), Some(5.0 + TIMEOUT));
        assert_eq!(gate.held_until(5.0 + TIMEOUT, TIMEOUT), None);
        assert_eq!(gate.held_until(6.0, TIMEOUT), None);
    }

    #[test]
    fn a_tick_or_an_answer_that_nothing_was_presented_opens_the_gate_at_once() {
        let mut gate = FrameGate::default();

        gate.close(5.0);
        gate.open();

        assert_eq!(gate.held_until(5.01, TIMEOUT), None);
    }

    #[test]
    fn closing_again_starts_the_time_over() {
        let mut gate = FrameGate::default();

        gate.close(5.0);
        gate.close(5.08);

        assert_eq!(gate.held_until(5.15, TIMEOUT), Some(5.08 + TIMEOUT));
    }
}
