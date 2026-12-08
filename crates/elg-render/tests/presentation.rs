//! The callbacks asked of a window's presented frames, and the frames they wait for: the
//! bookkeeping of one window with plain sequence numbers. No GPU, no window.

use elg_core::{begin_app_errors, end_app_errors};
use elg_render::{Call, Callback, FrameOutcome, WindowPresentation, call_presented};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Reporting as while an app runs, until it goes.
struct Run;

impl Run {
    fn new() -> Self {
        begin_app_errors();

        Self
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        end_app_errors();
    }
}

/// Counts a drop, once for the closure that holds it.
struct Guard(Rc<Cell<u32>>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

/// What the callbacks of one window were called with, in order, and how many were dropped.
#[derive(Default, Clone)]
struct Heard {
    calls: Rc<RefCell<Vec<(i32, bool)>>>,
    dropped: Rc<Cell<u32>>,
}

impl Heard {
    /// A callback that notes its call, and counts its drop.
    fn callback(&self, id: i32) -> Callback {
        let calls = self.calls.clone();
        let guard = Guard(self.dropped.clone());

        Box::new(move |presented| {
            let _guard = &guard;

            calls.borrow_mut().push((id, presented));
        })
    }
}

type Calls = Vec<(i32, bool)>;

/// The callbacks that are ready, as the loop calls them.
fn take(presentation: &mut WindowPresentation, heard: &Heard) -> Calls {
    let mut calls = Vec::new();

    presentation.take_ready(&mut calls);

    let before = heard.calls.borrow().len();

    call_presented(&mut calls);

    heard.calls.borrow()[before..].to_vec()
}

/// Like `take`, for a presentation that the callbacks themselves use: the ready calls are moved out
/// before any is called, so nothing is borrowed while they run.
fn take_shared(presentation: &Rc<RefCell<WindowPresentation>>, heard: &Heard) -> Calls {
    let mut calls = Vec::new();

    presentation.borrow_mut().take_ready(&mut calls);

    let before = heard.calls.borrow().len();

    call_presented(&mut calls);

    heard.calls.borrow()[before..].to_vec()
}

/// A turn of the loop in which a frame is posted: it ends with the window settled.
fn post_in_turn(presentation: &mut WindowPresentation, sequence: u64, scheduled: bool) {
    presentation.posted(sequence);
    presentation.settle(scheduled);
}

#[test]
fn a_callback_asked_before_any_frame_waits_for_the_first_frame_that_is_drawn() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.ask(heard.callback(1));
    presentation.settle(false);

    assert!(!presentation.ready());
    assert!(!presentation.waiting());

    post_in_turn(&mut presentation, 3, false);

    assert!(presentation.waiting());

    presentation.resulted(3, FrameOutcome::Presented);

    assert_eq!(take(&mut presentation, &heard), vec![(1, true)]);
}

#[test]
fn a_callback_is_about_the_frame_that_its_turn_posted_after_the_ask() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 1, false);
    presentation.resulted(1, FrameOutcome::Presented);
    presentation.ask(heard.callback(1));
    post_in_turn(&mut presentation, 2, false);

    assert!(take(&mut presentation, &heard).is_empty());

    presentation.resulted(2, FrameOutcome::Hidden);

    assert_eq!(take(&mut presentation, &heard), vec![(1, false)]);
}

#[test]
fn a_callback_asked_while_a_frame_has_no_outcome_is_about_that_frame() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.posted(5);
    presentation.ask(heard.callback(1));
    presentation.settle(false);

    assert!(presentation.waiting());

    presentation.resulted(5, FrameOutcome::Presented);

    assert_eq!(take(&mut presentation, &heard), vec![(1, true)]);
}

#[test]
fn a_callback_is_about_the_latest_frame_that_was_posted_in_its_turn() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.ask(heard.callback(1));
    presentation.posted(2);
    presentation.posted(3);
    presentation.settle(false);
    presentation.resulted(2, FrameOutcome::Presented);

    assert!(
        take(&mut presentation, &heard).is_empty(),
        "not about frame 2"
    );

    presentation.resulted(3, FrameOutcome::Hidden);

    assert_eq!(take(&mut presentation, &heard), vec![(1, false)]);
}

#[test]
fn a_callback_asked_with_damage_or_an_animation_not_yet_drawn_waits_for_the_frame_that_draws_it() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 1, false);
    presentation.resulted(1, FrameOutcome::Presented);
    presentation.ask(heard.callback(1));

    // The turn ends with damage that no frame has drawn.
    presentation.settle(true);

    assert!(!presentation.ready());
    assert!(!presentation.waiting());

    // That frame, in a turn that ends with the animation still running.
    presentation.posted(2);
    presentation.settle(true);

    assert!(presentation.waiting());

    presentation.resulted(2, FrameOutcome::Hidden);

    assert_eq!(take(&mut presentation, &heard), vec![(1, false)]);
}

#[test]
fn with_no_frame_scheduled_a_callback_gets_the_outcome_of_the_last_frame_that_was_drawn() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 1, false);
    presentation.resulted(1, FrameOutcome::Presented);
    presentation.ask(heard.callback(1));
    presentation.settle(false);

    assert_eq!(take(&mut presentation, &heard), vec![(1, true)]);

    // A frame with no damage is no frame that was drawn: the one before it still counts.
    post_in_turn(&mut presentation, 2, false);
    presentation.resulted(2, FrameOutcome::NoDamage);
    presentation.ask(heard.callback(2));
    presentation.settle(false);

    assert_eq!(take(&mut presentation, &heard), vec![(2, true)]);

    // One that was drawn while the window was hidden is, and it was not presented.
    post_in_turn(&mut presentation, 3, false);
    presentation.resulted(3, FrameOutcome::Hidden);
    presentation.ask(heard.callback(3));
    presentation.settle(false);

    assert_eq!(take(&mut presentation, &heard), vec![(3, false)]);
}

#[test]
fn a_frame_with_no_damage_answers_no_callback_the_last_frame_drawn_does_or_the_first_to_come() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 1, false);
    presentation.resulted(1, FrameOutcome::Presented);
    presentation.ask(heard.callback(1));

    // The turn's frame, in which nothing changed.
    post_in_turn(&mut presentation, 2, false);
    presentation.resulted(2, FrameOutcome::NoDamage);

    assert_eq!(take(&mut presentation, &heard), vec![(1, true)]);

    // Before any frame was drawn it waits for the first.
    let mut fresh = WindowPresentation::new();

    fresh.ask(heard.callback(2));
    post_in_turn(&mut fresh, 1, false);
    fresh.resulted(1, FrameOutcome::NoDamage);

    assert!(take(&mut fresh, &heard).is_empty());
    assert!(!fresh.waiting());

    post_in_turn(&mut fresh, 2, false);
    fresh.resulted(2, FrameOutcome::Hidden);

    assert_eq!(take(&mut fresh, &heard), vec![(2, false)]);
}

#[test]
fn an_earlier_frame_of_the_turn_that_was_drawn_answers_when_the_latest_has_no_damage() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.ask(heard.callback(1));
    presentation.posted(1);
    presentation.posted(2);
    presentation.settle(false);
    presentation.resulted(1, FrameOutcome::Presented);

    assert!(take(&mut presentation, &heard).is_empty());

    // Nothing changed after frame 1.
    presentation.resulted(2, FrameOutcome::NoDamage);

    assert_eq!(take(&mut presentation, &heard), vec![(1, true)]);
}

#[test]
fn a_frame_that_the_mailbox_replaced_answers_with_the_frame_that_replaced_it() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    presentation.posted(2);
    presentation.ask(heard.callback(2));
    presentation.settle(false);

    // Frame 1 never reached the render thread: frame 2 replaced it, and its outcome is for both.
    presentation.resulted(2, FrameOutcome::Presented);

    assert_eq!(take(&mut presentation, &heard), vec![(1, true), (2, true)]);
}

#[test]
fn a_frame_that_could_not_be_drawn_has_no_outcome_the_next_frame_that_is_drawn_answers_for_it() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false);

    // The render thread reported nothing for frame 1.
    presentation.posted(2);
    presentation.resulted(2, FrameOutcome::Presented);

    assert_eq!(take(&mut presentation, &heard), vec![(1, true)]);
}

#[test]
fn an_outcome_that_is_reported_again_is_ignored() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 4, false);
    presentation.resulted(4, FrameOutcome::Presented);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    take(&mut presentation, &heard);

    // A replay on a new device.
    presentation.resulted(4, FrameOutcome::Hidden);
    presentation.resulted(3, FrameOutcome::Hidden);
    presentation.ask(heard.callback(2));
    presentation.settle(false);

    // The last outcome is still the first one that was reported.
    assert_eq!(take(&mut presentation, &heard), vec![(2, true)]);
}

#[test]
fn callbacks_are_called_in_the_order_they_were_asked_and_the_ones_after_a_panicking_one_still_are()
{
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.posted(1);
    presentation.ask(heard.callback(1));

    let calls = heard.calls.clone();

    presentation.ask(Box::new(move |_| {
        calls.borrow_mut().push((2, true));

        panic!("the app's callback panics");
    }));
    presentation.ask(heard.callback(3));
    presentation.settle(false);
    presentation.resulted(1, FrameOutcome::Presented);

    assert_eq!(
        take(&mut presentation, &heard),
        vec![(1, true), (2, true), (3, true)]
    );
    assert!(
        !WindowPresentation::calling_callbacks(),
        "the state of calling ended"
    );
}

#[test]
fn a_callback_that_asks_again_is_asked_in_the_next_turn() {
    let _run = Run::new();
    let presentation = Rc::new(RefCell::new(WindowPresentation::new()));
    let heard = Heard::default();

    post_in_turn(&mut presentation.borrow_mut(), 1, false);
    presentation
        .borrow_mut()
        .resulted(1, FrameOutcome::Presented);

    let again = presentation.clone();
    let inner = heard.clone();
    let calls = heard.calls.clone();

    presentation.borrow_mut().ask(Box::new(move |_| {
        calls.borrow_mut().push((1, true));
        again.borrow_mut().ask(inner.callback(2));
    }));
    presentation.borrow_mut().settle(false);

    assert_eq!(take_shared(&presentation, &heard), vec![(1, true)]);

    // Asked from a callback, it is not settled in the turn it was asked in, and a turn of its own
    // settles it.
    assert!(presentation.borrow().deferred());

    presentation.borrow_mut().settle(false);

    assert!(!presentation.borrow().ready());

    presentation.borrow_mut().begin_turn();

    assert!(!presentation.borrow().deferred());

    presentation.borrow_mut().settle(false);

    assert_eq!(take_shared(&presentation, &heard), vec![(2, true)]);
}

#[test]
fn the_callbacks_of_a_window_that_closes_are_handed_over_with_the_outcome_that_is_known_or_false() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false);

    // Known, not called yet.
    presentation.resulted(1, FrameOutcome::Presented);

    // Asked after it: no frame of its own, and nothing known yet.
    presentation.ask(heard.callback(2));
    presentation.ask(heard.callback(3));
    presentation.settle(true);

    let mut gone: Vec<Call> = Vec::new();

    presentation.close(&mut gone);

    assert_eq!(gone.len(), 3);
    assert!(gone[0].presented, "its frame's outcome was known");
    assert!(!gone[1].presented, "not known");
    assert!(!gone[2].presented);
    assert!(presentation.closed());
    assert!(!presentation.ready());

    // After the window closed: dropped at once.
    presentation.ask(heard.callback(4));

    assert!(!presentation.ready());
    assert!(heard.calls.borrow().is_empty());
    assert_eq!(heard.dropped.get(), 1, "the one that was dropped at once");

    gone.clear();

    assert_eq!(heard.dropped.get(), 4, "each once");
}

#[test]
fn a_callback_that_no_frame_was_found_for_yet_gets_the_last_outcome_known_when_its_window_closes() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 1, false);
    presentation.resulted(1, FrameOutcome::Presented);

    // Closed before its turn settles it.
    presentation.ask(heard.callback(1));

    let mut gone = Vec::new();

    presentation.close(&mut gone);

    assert_eq!(gone.len(), 1);
    assert!(gone[0].presented);

    // No frame drawn at all: nothing is known.
    let mut fresh = WindowPresentation::new();

    fresh.ask(heard.callback(2));

    let mut gone = Vec::new();

    fresh.close(&mut gone);

    assert_eq!(gone.len(), 1);
    assert!(!gone[0].presented);
}

#[test]
fn a_callback_that_waited_for_a_scheduled_frame_is_about_the_latest_frame_posted_in_the_turn_that_follows()
 {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 1, false);
    presentation.resulted(1, FrameOutcome::Presented);
    presentation.ask(heard.callback(1));

    // Damage that no frame has drawn: it waits for the next frame.
    presentation.settle(true);

    // Two frames in the turn after: the live resize one, then the turn's own.
    presentation.posted(2);
    presentation.posted(3);
    presentation.settle(false);
    presentation.resulted(2, FrameOutcome::Presented);

    assert!(take(&mut presentation, &heard).is_empty());

    presentation.resulted(3, FrameOutcome::Hidden);

    assert_eq!(take(&mut presentation, &heard), vec![(1, false)]);
}

#[test]
fn the_callbacks_of_a_window_that_is_still_open_when_the_run_ends_are_dropped_uncalled() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    presentation.end();

    assert!(heard.calls.borrow().is_empty());
    assert_eq!(heard.dropped.get(), 1);
    assert!(presentation.closed());
}

#[test]
fn a_callback_is_never_called_by_the_ask_that_made_it_even_when_its_outcome_is_known() {
    let _run = Run::new();
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 1, false);
    presentation.resulted(1, FrameOutcome::Presented);

    // The outcome is known, and asking calls nothing: the turn settles it, and the loop calls it.
    presentation.ask(heard.callback(1));

    assert!(heard.calls.borrow().is_empty());
    assert!(!presentation.ready());

    presentation.settle(false);

    assert!(presentation.ready());
    assert!(
        heard.calls.borrow().is_empty(),
        "settling calls nothing either"
    );
    assert_eq!(take(&mut presentation, &heard), vec![(1, true)]);
}

#[test]
fn the_state_of_calling_ends_when_a_callback_panics_outside_a_run_and_the_panic_goes_on() {
    // No app is running, so the panic of an app's callback goes to whoever called.
    let mut presentation = WindowPresentation::new();
    let heard = Heard::default();

    post_in_turn(&mut presentation, 1, false);
    presentation.resulted(1, FrameOutcome::Presented);
    presentation.ask(Box::new(|_| panic!("the app's callback panics")));
    presentation.settle(false);

    let mut calls = Vec::new();

    presentation.take_ready(&mut calls);

    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        call_presented(&mut calls);
    }));

    assert!(unwound.is_err());
    assert!(
        !WindowPresentation::calling_callbacks(),
        "left even by a panic"
    );

    // So a callback asked after it is an ordinary one, not put off to the next turn.
    presentation.ask(heard.callback(2));

    assert!(!presentation.deferred());
}
