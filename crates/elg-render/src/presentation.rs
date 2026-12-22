//! The callbacks an app asked a window for, to hear whether a frame was presented, and the frames
//! they wait for.
//!
//! It belongs to the UI thread and knows nothing of the GPU or the platform: a frame is a sequence
//! number, and what became of it is what the render thread reported.
//!
//! A callback starts unbound. The turn that asked it ends in [`settle`](WindowPresentation::settle),
//! which binds it to the latest frame posted that has no outcome yet, or gives it the outcome of the
//! last frame drawn, or leaves it waiting for a frame that is about to be posted. The callback
//! gets the outcome the render thread reports for its frame.

use crate::{FrameOutcome, was_presented};
use elg_core::{AppCode, run_app_code};
use std::cell::Cell;

/// What is called with whether the frame was presented. It belongs to the UI thread.
pub type Callback = Box<dyn FnOnce(bool)>;

/// A callback that can be called, with the answer it is called with.
pub struct Call {
    pub callback: Callback,
    pub presented: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Asked while callbacks were being called: it waits for the next turn.
    Deferred,
    /// Asked in this turn, and not settled yet.
    Unbound,
    /// Waits for a frame that is scheduled and not posted yet.
    Awaiting,
    /// Waits for the outcome of the frame `frame`.
    Bound,
    CalledYes,
    CalledNo,
}

struct Entry {
    callback: Option<Callback>,
    state: State,
    /// The frame it waits for, when bound.
    frame: u64,
    /// Bound in the turn that is not settled yet: a later frame of the turn takes its place.
    fresh: bool,
}

thread_local! {
    /// Whether callbacks are being called, on this thread, which is the UI thread.
    static CALLING: Cell<bool> = const { Cell::new(false) };
}

/// The callbacks of one window.
#[derive(Default)]
pub struct WindowPresentation {
    entries: Vec<Entry>,
    /// The newest sequence posted.
    posted: u64,
    /// The newest sequence an outcome was taken for.
    resulted: u64,
    /// Whether the last frame that was drawn was presented.
    last: Option<bool>,
    closed: bool,
}

impl WindowPresentation {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether any presentation callbacks are currently tracked (unbound, awaiting, bound, or deferred).
    pub fn has_callbacks(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Keeps `callback` until it is called. One asked while callbacks are being called waits for the
    /// next turn, and one asked of a window that has closed is dropped.
    pub fn ask(&mut self, callback: Callback) {
        if self.closed {
            return;
        }

        let state = if Self::calling_callbacks() {
            State::Deferred
        } else {
            State::Unbound
        };

        self.entries.push(Entry {
            callback: Some(callback),
            state,
            frame: 0,
            fresh: false,
        });
    }

    /// A new turn starts: what was asked while callbacks were called now counts as asked in it.
    pub fn begin_turn(&mut self) {
        for entry in &mut self.entries {
            if entry.state == State::Deferred {
                entry.state = State::Unbound;
            }
        }
    }

    /// A frame with this sequence was posted: the callbacks that a turn left waiting for the frame
    /// that is scheduled are about it.
    pub fn posted(&mut self, sequence: u64) {
        self.posted = self.posted.max(sequence);

        for entry in &mut self.entries {
            let takes =
                entry.state == State::Awaiting || (entry.state == State::Bound && entry.fresh);

            if takes {
                // The latest frame of the turn after the one that asked.
                entry.state = State::Bound;
                entry.frame = sequence;
                entry.fresh = true;
            }
        }
    }

    /// The render thread reported the outcome of the frame with this sequence, and of the frames
    /// before it that have no outcome of their own. A frame with no damage answers no callback: they
    /// get the outcome of the last frame that was drawn, or wait for the first.
    pub fn resulted(&mut self, sequence: u64, outcome: FrameOutcome) {
        // What a replay on a new device reports again.
        if sequence <= self.resulted {
            return;
        }

        self.resulted = sequence;

        let drawn = outcome != FrameOutcome::NoDamage;

        if drawn {
            self.last = Some(was_presented(outcome));
        }

        for entry in &mut self.entries {
            if entry.state != State::Bound || entry.frame > sequence {
                continue;
            }

            entry.state = match self.last {
                Some(true) => State::CalledYes,
                Some(false) => State::CalledNo,
                None => State::Unbound,
            };
        }
    }

    /// The end of a turn. `scheduled`: the window has damage or an animation that a frame will draw,
    /// which the callbacks asked in the turn wait for. Otherwise they are bound to the latest frame
    /// that has no outcome yet, or get the outcome of the last frame drawn, or wait until a frame is.
    pub fn settle(&mut self, scheduled: bool) {
        for entry in &mut self.entries {
            // The turn is over: a frame posted from now on is for the callbacks asked after it.
            entry.fresh = false;

            if entry.state != State::Unbound {
                continue;
            }

            if scheduled {
                entry.state = State::Awaiting;
            } else if self.posted > self.resulted {
                entry.state = State::Bound;
                entry.frame = self.posted;
            } else if let Some(presented) = self.last {
                entry.state = if presented {
                    State::CalledYes
                } else {
                    State::CalledNo
                };
            }

            // Otherwise no frame was drawn yet: the first one that is, answers.
        }
    }

    /// Moves the callbacks that have an outcome to `out`, in the order they were asked.
    pub fn take_ready(&mut self, out: &mut Vec<Call>) {
        let entries = std::mem::take(&mut self.entries);

        for mut entry in entries {
            let answer = match entry.state {
                State::CalledYes => Some(true),
                State::CalledNo => Some(false),
                _ => None,
            };

            match (answer, entry.callback.take()) {
                (Some(presented), Some(callback)) => out.push(Call {
                    callback,
                    presented,
                }),
                (_, callback) => {
                    entry.callback = callback;
                    self.entries.push(entry);
                }
            }
        }
    }

    /// The window closed: moves every callback that was not called to `out`, with the outcome of its
    /// frame if that is known, and false if not. One with no frame yet is about the last frame that
    /// had damage, if there was one.
    pub fn close(&mut self, out: &mut Vec<Call>) {
        for entry in std::mem::take(&mut self.entries) {
            let unplaced = matches!(entry.state, State::Deferred | State::Unbound);
            let known = entry.state == State::CalledYes || (unplaced && self.last == Some(true));

            if let Some(callback) = entry.callback {
                out.push(Call {
                    callback,
                    presented: known,
                });
            }
        }

        self.closed = true;
    }

    /// The run ends: drops every callback, uncalled.
    pub fn end(&mut self) {
        self.entries.clear();
        self.closed = true;
    }

    /// Whether a callback can be called now.
    pub fn ready(&self) -> bool {
        self.entries
            .iter()
            .any(|e| matches!(e.state, State::CalledYes | State::CalledNo))
    }

    /// Whether callbacks wait for a frame's outcome.
    pub fn waiting(&self) -> bool {
        self.entries.iter().any(|e| e.state == State::Bound)
    }

    /// Whether a callback was asked while callbacks were called, which a turn of its own settles.
    pub fn deferred(&self) -> bool {
        self.entries.iter().any(|e| e.state == State::Deferred)
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    /// Whether callbacks are being called, by [`call_presented`].
    pub fn calling_callbacks() -> bool {
        CALLING.with(Cell::get)
    }
}

/// Leaves the state of calling callbacks, however the calls end.
struct Calling;

impl Calling {
    fn enter() -> Self {
        CALLING.with(|calling| calling.set(true));

        Self
    }
}

impl Drop for Calling {
    fn drop(&mut self) {
        CALLING.with(|calling| calling.set(false));
    }
}

/// Calls the callbacks, in order, each as app code that is reported when it panics; the ones after a
/// panicking one still run. Callbacks that ask again wait for the next turn. Each is dropped when
/// it has been called, with what it holds.
pub fn call_presented(calls: &mut Vec<Call>) {
    let _calling = Calling::enter();

    for call in calls.drain(..) {
        let Call {
            callback,
            presented,
        } = call;

        run_app_code(AppCode::Callback, move || callback(presented));
    }
}
