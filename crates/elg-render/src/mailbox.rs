//! The hand-off from the UI thread to the render thread.
//!
//! Frames are coalesced: posting a frame for a window replaces that window's pending frame, so a
//! slow GPU never builds up a backlog. Every post returns a sequence number the UI thread can wait
//! on, and what the render thread reports for the frames it took comes back with the progress it
//! made, under one lock.

use crate::{FrameResult, WindowFrame};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Everything posted since the render thread last took work.
#[derive(Debug)]
pub struct RenderBatch<C> {
    /// In the order they were posted.
    pub commands: Vec<C>,
    /// One for each window that has a pending frame, in the order the windows first got one since
    /// the last take; the frame in each is the newest. Commands and frames are kept apart: the
    /// render thread runs every command of a batch before any of its frames.
    pub frames: Vec<WindowFrame>,
    /// The sequence of the last post when the batch was taken, commands included.
    pub sequence: u64,
}

impl<C> Default for RenderBatch<C> {
    fn default() -> Self {
        Self {
            commands: Vec::new(),
            frames: Vec::new(),
            sequence: 0,
        }
    }
}

type Waker = Arc<dyn Fn() + Send + Sync>;

struct State<C> {
    commands: Vec<C>,
    frames: Vec<WindowFrame>,
    /// How many posts there have been, of commands and of frames.
    posted: u64,
    /// Everything up to this sequence has been dealt with by the render thread.
    done: u64,
    stop: bool,
    closed: bool,
    /// Set by `wake`, until the next take.
    woken: bool,
    results: Vec<FrameResult>,
    /// As the last [`FrameMailbox::take_results`] was told.
    waiting: bool,
    results_waker: Option<Waker>,
}

/// The mailbox between the UI thread and the render thread. `C` is what the render thread is told
/// to do besides drawing frames: add a window, remove one, and so on.
pub struct FrameMailbox<C> {
    state: Mutex<State<C>>,
    work_ready: Condvar,
    work_done: Condvar,
    /// How many times a call waited, or could have: see [`blocked_waits`](Self::blocked_waits).
    blocked: AtomicU64,
}

impl<C> Default for FrameMailbox<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> FrameMailbox<C> {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                commands: Vec::new(),
                frames: Vec::new(),
                posted: 0,
                done: 0,
                stop: false,
                closed: false,
                woken: false,
                results: Vec::new(),
                waiting: false,
                results_waker: None,
            }),
            work_ready: Condvar::new(),
            work_done: Condvar::new(),
            blocked: AtomicU64::new(0),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<C>> {
        // A thread that panicked while holding the lock leaves nothing half done: every change is
        // a push, a replace or a store.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    // --- The UI thread ---

    /// Queues a command and returns its sequence. After the render thread closed the mailbox, it
    /// queues nothing and returns the sequence everything is done up to.
    pub fn post_command(&self, command: C) -> u64 {
        let mut state = self.lock();

        if state.closed {
            return state.done;
        }

        state.commands.push(command);
        state.posted += 1;

        self.work_ready.notify_one();

        state.posted
    }

    /// Queues a frame, giving it its sequence, and returns it. A pending frame of the same window
    /// is replaced, in its place, and the replacement asks to show the window again if either did.
    pub fn post_frame(&self, mut frame: WindowFrame) -> u64 {
        let mut state = self.lock();

        if state.closed {
            return state.done;
        }

        frame.sequence = state.posted + 1;

        let pending = state.frames.iter_mut().find(|p| p.window == frame.window);

        match pending {
            Some(pending) => {
                frame.show_again |= pending.show_again;
                *pending = frame;
            }
            None => state.frames.push(frame),
        }

        state.posted += 1;

        self.work_ready.notify_one();

        state.posted
    }

    /// Waits until the render thread has finished everything up to `sequence`, or the mailbox is
    /// closed. Returns false when `timeout` passes first.
    pub fn wait_until_done(&self, sequence: u64, timeout: Duration) -> bool {
        self.blocked.fetch_add(1, Ordering::Relaxed);

        let state = self.lock();

        let (state, _) = self
            .work_done
            .wait_timeout_while(state, timeout, |s| !(s.closed || s.done >= sequence))
            .unwrap_or_else(|e| e.into_inner());

        state.closed || state.done >= sequence
    }

    /// Appends to `out`, in the order given, the results `mark_done` was given since the last call,
    /// and returns how far the render thread is done, read together with them: whoever finds a
    /// sequence done finds its results here or already taken.
    ///
    /// `waiting` says the caller waits for results, so that a `mark_done` that has some calls the
    /// waker. It holds until the next call.
    pub fn take_results(&self, out: &mut Vec<FrameResult>, waiting: bool) -> u64 {
        let mut state = self.lock();

        out.append(&mut state.results);
        state.waiting = waiting;

        state.done
    }

    /// Says whether the caller of `take_results` wants to be woken when results come, as that call does, for a caller
    /// that posts a frame whose answer it waits for after it took the results of the turn.
    pub fn wake_for_results(&self, wanted: bool) {
        self.lock().waiting = wanted;
    }

    /// Calls the waker of the results, whether or not the caller of `take_results` said it waits: for what the render
    /// thread did of its own that the UI thread must see to (an image it holds for it).
    pub fn wake_results(&self) {
        let waker = self.lock().results_waker.clone();

        if let Some(waker) = waker {
            waker();
        }
    }

    /// Sets what is called, on the render thread and with no lock held, when `mark_done` is given
    /// results while the caller of `take_results` said it waits. It should only wake the UI thread.
    pub fn set_results_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        self.lock().results_waker = Some(waker);
    }

    /// Makes every take return `None` from now on.
    pub fn request_stop(&self) {
        self.lock().stop = true;
        self.work_ready.notify_all();
    }

    // --- Any thread ---

    /// Makes the render thread's take, the current one or else the next, return even when nothing
    /// was posted: to look for new frames of the video sources shown.
    pub fn wake(&self) {
        self.lock().woken = true;
        self.work_ready.notify_one();
    }

    // --- The render thread ---

    fn nothing_to_take(state: &State<C>) -> bool {
        !state.stop && !state.woken && state.commands.is_empty() && state.frames.is_empty()
    }

    fn drain(mut state: MutexGuard<'_, State<C>>) -> Option<RenderBatch<C>> {
        if state.stop {
            return None;
        }

        state.woken = false;

        Some(RenderBatch {
            commands: std::mem::take(&mut state.commands),
            frames: std::mem::take(&mut state.frames),
            sequence: state.posted,
        })
    }

    /// Waits for work or a wake, and takes it all; the batch is empty after a wake alone. `None`
    /// once a stop was requested, whatever is pending.
    pub fn take(&self) -> Option<RenderBatch<C>> {
        self.blocked.fetch_add(1, Ordering::Relaxed);

        let mut state = self.lock();

        while Self::nothing_to_take(&state) {
            state = self
                .work_ready
                .wait(state)
                .unwrap_or_else(|e| e.into_inner());
        }

        Self::drain(state)
    }

    /// Like [`take`](Self::take), but gives up after `timeout` with an empty batch.
    pub fn take_for(&self, timeout: Duration) -> Option<RenderBatch<C>> {
        self.blocked.fetch_add(1, Ordering::Relaxed);

        let state = self.lock();

        let (state, _) = self
            .work_ready
            .wait_timeout_while(state, timeout, |s| Self::nothing_to_take(s))
            .unwrap_or_else(|e| e.into_inner());

        Self::drain(state)
    }

    /// Waits up to `timeout` before taking frames, waking early when a stop or a command is posted
    /// so shutdown and window management are not stalled.
    pub fn wait_for_pace(&self, timeout: Duration) {
        let state = self.lock();
        let _ = self
            .work_ready
            .wait_timeout_while(state, timeout, |s| !s.stop && s.commands.is_empty())
            .unwrap_or_else(|e| e.into_inner());
    }

    /// Takes what was posted, without waiting. `None` when nothing was posted, or a stop was
    /// requested. A wake that nothing was posted with is left for the next waiting take.
    pub fn try_take(&self) -> Option<RenderBatch<C>> {
        let state = self.lock();

        if state.stop || (state.commands.is_empty() && state.frames.is_empty()) {
            return None;
        }

        Self::drain(state)
    }

    /// Takes what was posted, or what a wake asked to look at (an empty batch), without waiting.
    /// `None` when there is neither, or a stop was requested. It is how a renderer that runs on the
    /// thread of the app takes its work, where no call may wait.
    pub fn take_now(&self) -> Option<RenderBatch<C>> {
        let state = self.lock();

        if Self::nothing_to_take(&state) {
            return None;
        }

        Self::drain(state)
    }

    /// Whether the render thread has finished everything up to `sequence`, or the mailbox is closed.
    /// The same as [`wait_until_done`](Self::wait_until_done) with no time to wait.
    pub fn is_done(&self, sequence: u64) -> bool {
        let state = self.lock();

        state.closed || state.done >= sequence
    }

    /// How many calls of [`wait_until_done`](Self::wait_until_done), [`take`](Self::take) and
    /// [`take_for`](Self::take_for) there have been, which are the calls that can wait. Where nothing
    /// may wait, as on the web, tests expect it to stay as it was.
    pub fn blocked_waits(&self) -> u64 {
        self.blocked.load(Ordering::Relaxed)
    }

    /// Marks everything up to `sequence` done, with the results of the frames drawn for it, queued
    /// in the same step so they are there for whoever sees `sequence` done. Progress never goes
    /// back.
    pub fn mark_done(&self, sequence: u64, results: &[FrameResult]) {
        self.mark_done_and_wake(sequence, results, false);
    }

    /// Like [`mark_done`](Self::mark_done), and with `force_wake` calls the results waker even
    /// when `results` is empty or the caller did not say it waits (for an image held for the UI
    /// thread to present).
    pub fn mark_done_and_wake(&self, sequence: u64, results: &[FrameResult], force_wake: bool) {
        let waker = {
            let mut state = self.lock();

            state.done = state.done.max(sequence);
            state.results.extend_from_slice(results);

            self.work_done.notify_all();

            let wanted = force_wake || (state.waiting && !results.is_empty());

            wanted.then(|| state.results_waker.clone()).flatten()
        };

        if let Some(waker) = waker {
            waker();
        }
    }

    /// Whether a stop has been requested on this mailbox.
    pub fn stop_requested(&self) -> bool {
        self.lock().stop
    }

    /// The render thread is exiting: drops what is pending and lets every waiter go. Posts after it
    /// queue nothing.
    pub fn close(&self) {
        let mut state = self.lock();

        state.closed = true;
        state.done = state.posted;
        state.commands.clear();
        state.frames.clear();

        let waker = state.results_waker.clone();

        drop(state);

        self.work_done.notify_all();

        // The UI thread learns that nothing more will be answered.
        if let Some(waker) = waker {
            waker();
        }
    }
}
