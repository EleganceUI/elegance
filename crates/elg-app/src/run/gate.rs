//! The gate of a window that the window system's clock paces.
//!
//! A window that has a clock of its own (a Wayland compositor's frame callbacks) builds one frame for each tick
//! of it, from the newest state, so that what is shown is as young as it can be and nothing waits for a timer
//! that would beat against the refresh of the screen. Posting a frame closes the gate; the next frame is not built
//! until the first of:
//!
//! 1. the tick (`Event::FrameDue`): the frame was shown and the display is ready for the next;
//! 2. the timeout: a tick that is lost, or never sent, must not leave a window with no frames.
//!
//! The answer of the render thread that the frame was not presented (it is the same as the one before, or the window
//! is hidden) has no tick to come for it: the gate is then held for a refresh from the answer (`State::Spaced`)
//! and not opened at once, or a window that keeps asking for frames that show nothing would be built as fast as the
//! UI thread and the render thread can answer each other.

/// How long a window waits for the tick of its clock before it builds again. The C++ original waits as long for the
/// present of a frame (`kPresentTimeout`).
pub(crate) const GATE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(100);

/// What a window waits for before it is built again.
#[derive(Debug, Default, Clone, Copy)]
enum State {
    /// Nothing: a frame may be built.
    #[default]
    Open,
    /// A frame was posted: its tick is waited for, until the time for it is up. When it was posted, on the clock of
    /// `seconds_now`.
    WaitingForTick { since: f64 },
    /// A frame was posted and the render thread said that it showed nothing (it was the same as the one before, or
    /// the window is hidden): no tick will come for it, and the window is not built again before this time, which
    /// is the spacing of the frames of a window that is not paced by ticks. A window that keeps asking for frames
    /// that show nothing (waiting for glyphs to arrive, say) is built a refresh apart and not as fast as the two
    /// threads can answer each other.
    Spaced { until: f64 },
}

/// Whether a frame of a window may be built, and until when it may not.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct FrameGate {
    state: State,
}

impl FrameGate {
    /// A frame was posted: no other is built until the display says it is ready, or the time is up.
    pub(super) fn close(&mut self, now: f64) {
        self.state = State::WaitingForTick { since: now };
    }

    /// Whether a frame was posted and its tick is waited for (or the word that it was not presented).
    pub(super) fn is_waiting(&self) -> bool {
        matches!(self.state, State::WaitingForTick { .. })
    }

    /// The display is ready: the next frame may be built now.
    pub(super) fn open(&mut self) {
        self.state = State::Open;
    }

    /// The frame that was waited for showed nothing and no tick will come: the next may be built `interval` seconds
    /// from `now`.
    pub(super) fn space(&mut self, now: f64, interval: f64) {
        self.state = State::Spaced {
            until: now + interval,
        };
    }

    /// When a frame may be built, whether that is still to come or has passed: none when the gate is open.
    /// `timeout` is in seconds.
    pub(super) fn due(&self, timeout: f64) -> Option<f64> {
        match self.state {
            State::Open => None,
            State::WaitingForTick { since } => Some(since + timeout),
            State::Spaced { until } => Some(until),
        }
    }
}

#[cfg(test)]
impl FrameGate {
    /// When a frame may be built, if it may not be at `now`; none when it may. As the run asks it.
    fn held_until(&self, now: f64, timeout: f64) -> Option<f64> {
        self.due(timeout).filter(|due| *due > now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMEOUT: f64 = 0.1;

    #[test]
    fn a_gate_that_was_not_closed_lets_a_frame_through() {
        assert_eq!(FrameGate::default().held_until(5.0, TIMEOUT), None);
        assert!(!FrameGate::default().is_waiting());
    }

    #[test]
    fn the_time_a_frame_is_due_is_still_said_once_it_has_passed_so_that_a_wait_for_it_is_not_a_wait_for_ever()
     {
        let mut gate = FrameGate::default();

        assert_eq!(gate.due(TIMEOUT), None, "open: nothing to wait for");

        gate.close(5.0);
        gate.space(5.002, 0.012);

        // Held at 5.010; by 5.020 the time has passed, and a loop that reckons its wait then still learns of it,
        // where `held_until` says nothing.
        assert_eq!(gate.held_until(5.010, TIMEOUT), Some(5.002 + 0.012));
        assert_eq!(gate.held_until(5.020, TIMEOUT), None);
        assert_eq!(gate.due(TIMEOUT), Some(5.002 + 0.012));
    }

    #[test]
    fn a_closed_gate_holds_until_the_time_is_up_and_then_lets_a_frame_through() {
        let mut gate = FrameGate::default();

        gate.close(5.0);

        assert!(gate.is_waiting());
        assert_eq!(gate.held_until(5.0, TIMEOUT), Some(5.0 + TIMEOUT));
        assert_eq!(gate.held_until(5.05, TIMEOUT), Some(5.0 + TIMEOUT));
        assert_eq!(gate.held_until(5.0 + TIMEOUT, TIMEOUT), None);
        assert_eq!(gate.held_until(6.0, TIMEOUT), None);
    }

    #[test]
    fn a_tick_opens_the_gate_at_once() {
        let mut gate = FrameGate::default();

        gate.close(5.0);
        gate.open();

        assert!(!gate.is_waiting());
        assert_eq!(gate.held_until(5.01, TIMEOUT), None);
    }

    #[test]
    fn a_frame_that_showed_nothing_holds_the_gate_for_the_spacing_and_not_for_the_time_of_a_tick() {
        let mut gate = FrameGate::default();

        gate.close(5.0);
        gate.space(5.002, 0.012);

        // No tick is waited for, and the next frame is not built at once either.
        assert!(!gate.is_waiting());
        assert_eq!(gate.held_until(5.003, TIMEOUT), Some(5.002 + 0.012));
        assert_eq!(gate.held_until(5.014, TIMEOUT), None);
    }

    #[test]
    fn a_tick_that_comes_while_the_gate_is_spaced_opens_it() {
        let mut gate = FrameGate::default();

        gate.space(5.0, 0.012);
        gate.open();

        assert_eq!(gate.held_until(5.001, TIMEOUT), None);
    }

    #[test]
    fn closing_again_starts_the_time_over() {
        let mut gate = FrameGate::default();

        gate.close(5.0);
        gate.close(5.08);

        assert_eq!(gate.held_until(5.15, TIMEOUT), Some(5.08 + TIMEOUT));
    }
}
