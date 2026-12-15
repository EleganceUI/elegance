//! When the next turn of the loop is run, from what the last one said and what happened since. A page
//! has two ways to be called: at its next frame, which comes at the pace of the display and not at
//! all while the tab is hidden, and after a time.

use crate::NextTurn;

/// A turn that is hidden from the user is run at this pace, in milliseconds: no frame comes for it.
const HIDDEN_PACE_MS: f64 = 100.0;

/// A turn due sooner than this, in milliseconds, is run at the next frame instead of after a time:
/// a timer is never as exact as that.
const SOON_MS: f64 = 8.0;

/// How the page is asked to run the next turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Plan {
    /// At the next frame of the display.
    Frame,
    /// After this many milliseconds.
    After(f64),
    /// Not until something happens, which asks for a turn.
    Nothing,
}

/// How to have the turn that `next` says run. `now` is in seconds on the clock of the turns, `hidden`
/// is whether the tab is hidden, and `again` is whether something happened since the turn that must
/// be seen by one: an event, or a call of the waker.
pub fn plan(next: NextTurn, now: f64, hidden: bool, again: bool) -> Plan {
    let planned = match next {
        NextTurn::Now if hidden => Plan::After(HIDDEN_PACE_MS),
        NextTurn::Now => Plan::Frame,
        NextTurn::At(due) => {
            let wait = ((due - now) * 1000.0).max(0.0);

            if wait < SOON_MS && !hidden {
                Plan::Frame
            } else {
                Plan::After(wait)
            }
        }
        NextTurn::OnEvent => Plan::Nothing,
    };

    if !again {
        return planned;
    }

    // What happened is seen at the next frame, which also puts the events of a flood together; a hidden
    // tab has no frame, and its turn is not delayed.
    match (planned, hidden) {
        (Plan::Frame, _) => Plan::Frame,
        (_, true) => Plan::After(0.0),
        (_, false) => Plan::Frame,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_that_is_due_at_once_is_run_at_the_next_frame_or_at_a_slow_pace_when_hidden() {
        assert_eq!(plan(NextTurn::Now, 5.0, false, false), Plan::Frame);
        assert_eq!(plan(NextTurn::Now, 5.0, true, false), Plan::After(100.0));
    }

    #[test]
    fn a_turn_due_at_a_time_is_run_after_the_wait_and_at_a_frame_when_that_is_sooner_than_a_timer_is_exact()
     {
        assert_eq!(
            plan(NextTurn::At(6.5), 5.0, false, false),
            Plan::After(1500.0)
        );
        assert_eq!(plan(NextTurn::At(5.004), 5.0, false, false), Plan::Frame);
        // Past its time, it is due now.
        assert_eq!(plan(NextTurn::At(4.0), 5.0, false, false), Plan::Frame);
        // A hidden tab has no frame to wait for.
        assert_eq!(
            plan(NextTurn::At(5.5), 5.0, true, false),
            Plan::After(500.0)
        );
        assert_eq!(plan(NextTurn::At(4.0), 5.0, true, false), Plan::After(0.0));
    }

    #[test]
    fn a_turn_for_an_event_is_not_planned_until_one_happens() {
        assert_eq!(plan(NextTurn::OnEvent, 5.0, false, false), Plan::Nothing);
    }

    #[test]
    fn what_happened_is_seen_at_the_next_frame_or_at_once_when_the_tab_is_hidden() {
        assert_eq!(plan(NextTurn::OnEvent, 5.0, false, true), Plan::Frame);
        assert_eq!(plan(NextTurn::OnEvent, 5.0, true, true), Plan::After(0.0));
        assert_eq!(plan(NextTurn::At(60.0), 5.0, false, true), Plan::Frame);
        assert_eq!(plan(NextTurn::At(60.0), 5.0, true, true), Plan::After(0.0));
        assert_eq!(plan(NextTurn::Now, 5.0, false, true), Plan::Frame);
    }
}
