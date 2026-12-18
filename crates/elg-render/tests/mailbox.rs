//! The mailbox between the UI thread and the render thread, as the render thread and the UI
//! thread use it.

use elg_geometry::Size;
use elg_paint::Color;
use elg_render::display::Scene;
use elg_render::{FrameMailbox, FrameOutcome, FrameResult, WindowFrame, WindowId, was_presented};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use std::time::Instant;

#[derive(Debug, PartialEq)]
enum Command {
    Remove(u32),
}

fn frame_of(window: u32) -> WindowFrame {
    let scene = Scene {
        size: Size::new(10.0, 10.0),
        scale: 1.0,
        background: Color::WHITE,
        commands: Vec::new(),
    };

    WindowFrame::new(WindowId(window), (10, 10), 1.0, Arc::new(scene))
}

fn result(window: u32, sequence: u64, outcome: FrameOutcome) -> FrameResult {
    FrameResult {
        window: WindowId(window),
        sequence,
        outcome,
        timings: Default::default(),
    }
}

const NOW: Duration = Duration::from_millis(0);
const LONG: Duration = Duration::from_secs(20);

#[test]
fn a_posted_frame_carries_the_sequence_that_post_returned() {
    let mailbox = FrameMailbox::new();

    let first = mailbox.post_frame(frame_of(1));
    let command = mailbox.post_command(Command::Remove(9));
    let second = mailbox.post_frame(frame_of(2));

    assert!(first < command && command < second);

    let batch = mailbox.take_for(NOW).unwrap();

    assert_eq!(batch.frames.len(), 2);
    assert_eq!(batch.frames[0].window, WindowId(1));
    assert_eq!(batch.frames[0].sequence, first);
    assert_eq!(batch.frames[1].window, WindowId(2));
    assert_eq!(batch.frames[1].sequence, second);
    assert_eq!(batch.commands, vec![Command::Remove(9)]);
    assert_eq!(batch.sequence, second);
}

#[test]
fn a_frame_that_replaces_another_of_its_window_carries_the_newer_sequence() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    let older = mailbox.post_frame(frame_of(1));
    let newer = mailbox.post_frame(frame_of(1));

    assert!(older < newer);

    let batch = mailbox.take_for(NOW).unwrap();

    assert_eq!(batch.frames.len(), 1);
    assert_eq!(batch.frames[0].sequence, newer);
    assert_eq!(batch.sequence, newer);
}

#[test]
fn a_frame_that_replaces_another_keeps_the_request_to_show_the_window_again() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    let mut exposed = frame_of(1);
    exposed.show_again = true;

    mailbox.post_frame(exposed);
    mailbox.post_frame(frame_of(1));
    mailbox.post_frame(frame_of(2));

    let batch = mailbox.take().unwrap();

    assert_eq!(batch.frames.len(), 2);

    for frame in &batch.frames {
        assert_eq!(frame.show_again, frame.window == WindowId(1));
    }
}

#[test]
fn a_replacement_takes_the_place_of_the_frame_it_replaces() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    mailbox.post_frame(frame_of(1));
    mailbox.post_frame(frame_of(2));

    let last = mailbox.post_frame(frame_of(1));
    let batch = mailbox.take().unwrap();
    let windows: Vec<_> = batch.frames.iter().map(|f| f.window).collect();

    assert_eq!(windows, vec![WindowId(1), WindowId(2)]);
    assert_eq!(batch.frames[0].sequence, last);
}

#[test]
fn the_results_of_mark_done_come_out_in_order_with_how_far_the_render_thread_is() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    let one = mailbox.post_frame(frame_of(1));
    let two = mailbox.post_frame(frame_of(2));

    mailbox.mark_done(
        two,
        &[
            result(1, one, FrameOutcome::NoDamage),
            result(2, two, FrameOutcome::Presented),
        ],
    );

    assert!(mailbox.wait_until_done(two, NOW));

    let mut taken = Vec::new();

    assert_eq!(mailbox.take_results(&mut taken, false), two);
    assert_eq!(
        taken,
        vec![
            result(1, one, FrameOutcome::NoDamage),
            result(2, two, FrameOutcome::Presented),
        ]
    );

    taken.clear();

    assert_eq!(mailbox.take_results(&mut taken, false), two);
    assert!(taken.is_empty(), "taken once");
}

#[test]
fn the_results_of_several_batches_are_kept_until_taken() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    mailbox.mark_done(1, &[result(1, 1, FrameOutcome::Hidden)]);
    mailbox.mark_done(2, &[result(1, 2, FrameOutcome::Presented)]);
    mailbox.mark_done(3, &[]);

    let mut taken = Vec::new();

    assert_eq!(mailbox.take_results(&mut taken, false), 3);
    assert_eq!(taken.len(), 2);
    assert_eq!(taken[0].outcome, FrameOutcome::Hidden);
    assert_eq!(taken[1].outcome, FrameOutcome::Presented);
}

#[test]
fn only_presented_counts_as_presented() {
    assert!(was_presented(FrameOutcome::Presented));
    assert!(!was_presented(FrameOutcome::NoDamage));
    assert!(!was_presented(FrameOutcome::Hidden));
}

#[test]
fn the_waker_is_called_when_results_come_while_the_caller_waits_for_them() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();

    mailbox.set_results_waker(Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));

    let one = [result(1, 1, FrameOutcome::Presented)];
    let mut taken = Vec::new();

    // Nobody waits.
    mailbox.mark_done(1, &one);
    assert_eq!(woken.load(Ordering::Relaxed), 0);

    // A batch with no frame of the UI thread's gives no result, and no wake-up.
    mailbox.take_results(&mut taken, true);
    mailbox.mark_done(2, &[]);
    assert_eq!(woken.load(Ordering::Relaxed), 0);

    mailbox.mark_done(3, &one);
    assert_eq!(woken.load(Ordering::Relaxed), 1);

    // Taking again, told that nobody waits, ends the wait.
    mailbox.take_results(&mut taken, false);
    mailbox.mark_done(4, &one);
    assert_eq!(woken.load(Ordering::Relaxed), 1);
}

#[test]
fn a_wake_before_the_take_makes_the_take_return_with_an_empty_batch() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    mailbox.wake();

    let batch = mailbox.take().unwrap();

    assert!(batch.frames.is_empty() && batch.commands.is_empty());

    // It was used up: the next take waits, and gives up after the time it is given.
    let started = Instant::now();
    let again = mailbox.take_for(Duration::from_millis(30)).unwrap();

    assert!(again.frames.is_empty());
    assert!(started.elapsed() >= Duration::from_millis(20));
}

#[test]
fn a_take_that_waits_returns_when_another_thread_posts_or_wakes() {
    let mailbox = Arc::new(FrameMailbox::<Command>::new());

    let poster = {
        let mailbox = mailbox.clone();

        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            mailbox.post_frame(frame_of(3))
        })
    };

    let batch = mailbox.take().unwrap();
    let sequence = poster.join().unwrap();

    assert_eq!(batch.frames[0].sequence, sequence);

    let waker = {
        let mailbox = mailbox.clone();

        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            mailbox.wake();
        })
    };

    let batch = mailbox.take().unwrap();

    waker.join().unwrap();

    assert!(batch.frames.is_empty());
}

#[test]
fn a_stop_ends_every_take_even_with_work_pending() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    mailbox.post_frame(frame_of(1));
    mailbox.request_stop();

    assert!(mailbox.take().is_none());
    assert!(mailbox.take_for(NOW).is_none());
    assert!(mailbox.try_take().is_none());
}

#[test]
fn try_take_does_not_wait_and_leaves_a_wake_alone() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    assert!(mailbox.try_take().is_none());

    mailbox.wake();

    assert!(mailbox.try_take().is_none(), "a wake is not work");
    assert!(
        mailbox.take_for(LONG).unwrap().frames.is_empty(),
        "and is kept"
    );

    mailbox.post_frame(frame_of(1));

    assert_eq!(mailbox.try_take().unwrap().frames.len(), 1);
}

#[test]
fn waiting_for_a_sequence_ends_when_it_is_done_and_gives_up_after_the_time() {
    let mailbox = Arc::new(FrameMailbox::<Command>::new());
    let sequence = mailbox.post_frame(frame_of(1));

    assert!(!mailbox.wait_until_done(sequence, Duration::from_millis(20)));

    let renderer = {
        let mailbox = mailbox.clone();

        std::thread::spawn(move || {
            let batch = mailbox.take().unwrap();

            mailbox.mark_done(batch.sequence, &[]);
        })
    };

    assert!(mailbox.wait_until_done(sequence, LONG));

    renderer.join().unwrap();
}

#[test]
fn results_that_arrive_while_the_caller_waits_wake_it() {
    let mailbox = Arc::new(FrameMailbox::<Command>::new());
    let (sender, received) = std::sync::mpsc::channel();

    mailbox.set_results_waker(Arc::new(move || {
        let _ = sender.send(());
    }));

    let mut taken = Vec::new();

    mailbox.take_results(&mut taken, true);

    let renderer = {
        let mailbox = mailbox.clone();

        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            mailbox.mark_done(1, &[result(1, 1, FrameOutcome::Presented)]);
        })
    };

    assert!(received.recv_timeout(LONG).is_ok());

    renderer.join().unwrap();

    // The result went in under the same lock as the progress.
    assert_eq!(mailbox.take_results(&mut taken, false), 1);
    assert_eq!(taken.len(), 1);
}

#[test]
fn progress_never_goes_back() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    mailbox.mark_done(5, &[]);
    mailbox.mark_done(3, &[]);

    assert_eq!(mailbox.take_results(&mut Vec::new(), false), 5);
}

#[test]
fn closing_releases_waiters_drops_what_is_pending_and_refuses_new_posts() {
    let mailbox: FrameMailbox<Command> = FrameMailbox::new();

    let pending = mailbox.post_frame(frame_of(1));
    mailbox.post_command(Command::Remove(1));
    mailbox.close();

    // Everything counts as done, whatever the time.
    assert!(mailbox.wait_until_done(pending + 100, NOW));

    // A post queues nothing and returns how far everything is done.
    let posted = mailbox.post_frame(frame_of(2));

    assert_eq!(posted, mailbox.take_results(&mut Vec::new(), false));
    assert!(mailbox.post_command(Command::Remove(2)) >= posted);
    assert!(mailbox.try_take().is_none());
}

#[test]
fn closing_wakes_the_ui_thread_that_waits_for_results() {
    let mailbox = FrameMailbox::<Command>::new();
    let woken = Arc::new(AtomicUsize::new(0));
    let counter = woken.clone();

    mailbox.set_results_waker(Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));

    mailbox.close();

    assert_eq!(woken.load(Ordering::Relaxed), 1);
}
