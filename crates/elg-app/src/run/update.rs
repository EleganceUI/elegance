//! When the update of a turn ends.
//!
//! An update is what the flushes of effects between two frames share, and what the implicit animations (the
//! `animation` modifiers) that fired in it apply to: it ends after a turn that built the frames, so that an
//! animation that fired once does not apply to what changes later. A window that is held back (a refresh has not
//! passed since its last frame) builds the frame of what changed a turn or two later, and what fired must still
//! apply to it, so the update goes on until the windows that were held back with changes have built them. Only
//! those: a window that changes later, or that only animates, does not keep it open, or with two windows at
//! different phases it would never end.

use elg_platform::WindowId;

/// The windows that the update that is going on waits for.
#[derive(Default)]
pub(super) struct UpdateWait {
    windows: Vec<WindowId>,
}

impl UpdateWait {
    /// Whether the update ends after the frames of this turn. `held` are the windows that have changes that this turn
    /// did not build, because they were held back, and `unbuilt` says of a window whether it still has changes to
    /// build (and is there).
    pub(super) fn ends(&mut self, held: Vec<WindowId>, unbuilt: impl Fn(WindowId) -> bool) -> bool {
        if self.windows.is_empty() {
            self.windows = held;
        } else {
            self.windows.retain(|window| unbuilt(*window));
        }

        self.windows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(numbers: &[u32]) -> Vec<WindowId> {
        numbers.iter().map(|n| WindowId(*n)).collect()
    }

    #[test]
    fn a_turn_in_which_no_window_with_changes_was_held_back_ends_the_update() {
        let mut wait = UpdateWait::default();

        assert!(wait.ends(Vec::new(), |_| true));
        assert!(wait.ends(Vec::new(), |_| true));
    }

    #[test]
    fn a_window_held_back_with_changes_keeps_the_update_until_it_has_built_them() {
        let mut wait = UpdateWait::default();
        let mut unbuilt = ids(&[1]);

        assert!(!wait.ends(ids(&[1]), |w| unbuilt.contains(&w)));
        assert!(!wait.ends(Vec::new(), |w| unbuilt.contains(&w)));

        unbuilt.clear();

        assert!(wait.ends(Vec::new(), |w| unbuilt.contains(&w)));
    }

    #[test]
    fn a_window_that_is_held_back_later_does_not_keep_an_update_that_is_going_on_open() {
        let mut wait = UpdateWait::default();
        let mut unbuilt = ids(&[1, 2]);

        // The first is waited for; the second is held back in a later turn, and is not added.
        assert!(!wait.ends(ids(&[1]), |w| unbuilt.contains(&w)));
        assert!(!wait.ends(ids(&[2]), |w| unbuilt.contains(&w)));

        unbuilt.retain(|w| *w != WindowId(1));

        assert!(wait.ends(ids(&[2]), |w| unbuilt.contains(&w)));
    }

    #[test]
    fn a_window_that_is_gone_is_not_waited_for() {
        let mut wait = UpdateWait::default();

        assert!(!wait.ends(ids(&[3]), |_| true));
        assert!(wait.ends(Vec::new(), |_| false));
    }

    #[test]
    fn the_next_update_waits_again_for_what_is_held_back_in_it() {
        let mut wait = UpdateWait::default();

        assert!(!wait.ends(ids(&[1]), |_| true));
        assert!(wait.ends(Vec::new(), |_| false));
        assert!(!wait.ends(ids(&[1]), |_| true));
    }
}
