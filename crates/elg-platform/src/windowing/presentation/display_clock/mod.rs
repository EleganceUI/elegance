//! The clock of the display, for the windows whose window system gives none of its own.
//!
//! A Wayland compositor says when a window may draw again (its frame callbacks, which winit delivers as a redraw);
//! the other window systems do not, but the display's refresh can still be heard: a source of the system ticks once
//! for each refresh of the display, on a thread of its own, and wakes the loop. Each window that asked for a tick
//! ([`Window::expect_frame_due`](crate::Window::expect_frame_due)) is then told that its next frame is due, the way a
//! window of a compositor is, and the app builds its frames at the pace of the display and in step with it, not on a
//! timer of its own that beats against it.
//!
//! The source is the system's: CVDisplayLink on macOS; on Windows a thread that waits for each composition of the
//! desktop window manager (`DwmFlush`); and on X11 a thread that the server tells of each vertical blank (Present).
//! Where there is none (an X server without Present), a window has no clock, and whoever builds its frames keeps the
//! pace.
//!
//! The source runs only while a window waits: a tick that finds no window waiting stops it, so that an app that
//! draws nothing is not woken at the rate of the display.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, target_os = "linux"))]
mod thread;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "macos")]
use macos::{Source, source};
#[cfg(windows)]
use windows::{Source, source};
#[cfg(target_os = "linux")]
use x11::{Source, source};

/// What is called on the thread of the source at each refresh of the display.
type Tick = Box<dyn Fn() + Send + Sync>;

/// The ticks of the display, while a window waits for them.
pub(in crate::windowing) struct DisplayClock {
    source: Source,
    /// A tick was sent to the loop and the loop has not taken it: no other is sent until it has, so that ticks do
    /// not pile up behind a loop that is busy.
    queued: Arc<AtomicBool>,
    /// Whether the source was started and not stopped since.
    running: Cell<bool>,
    /// How many ticks have come, for the pace of the changes of a window on the thread of the loop
    /// (`pace_change`).
    count: Arc<(Mutex<u64>, Condvar)>,
    /// How many ticks had come when the last change was let go on.
    paced: Cell<u64>,
}

impl DisplayClock {
    /// A clock that calls `wake` from the thread of its source at each refresh while it runs. None where the system
    /// has no source to give.
    pub(in crate::windowing) fn new(wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let queued = Arc::new(AtomicBool::new(false));
        let sent = queued.clone();
        let count = Arc::new((Mutex::new(0_u64), Condvar::new()));
        let counted = count.clone();
        let source = source(Box::new(move || {
            let (ticks, came) = &*counted;

            *ticks.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            came.notify_all();

            if !sent.swap(true, Ordering::AcqRel) {
                wake();
            }
        }))?;

        Some(Self {
            source,
            queued,
            running: Cell::new(false),
            count,
            paced: Cell::new(0),
        })
    }

    /// A window waits for the next tick: the source runs, if it was stopped.
    pub(in crate::windowing) fn want(&self) {
        if !self.running.replace(true) {
            self.source.start();
        }
    }

    /// Lets a change that the window system makes to a window (a resize by hand) go on no sooner than one refresh of
    /// the display after the last one did: at once where a tick came since, and otherwise at the next tick, or after
    /// `timeout`. A change that took longer than a refresh is not held for another, so the changes go at the rate of
    /// the display where they can, and as fast as they can where they cannot, never at half of it.
    pub(in crate::windowing) fn pace_change(&self, timeout: Duration) {
        self.want();

        let (ticks, came) = &*self.count;
        let ticks = ticks.lock().unwrap_or_else(PoisonError::into_inner);
        let paced = self.paced.get();
        let ticks = came
            .wait_timeout_while(ticks, timeout, |ticks| *ticks <= paced)
            .unwrap_or_else(PoisonError::into_inner)
            .0;

        self.paced.set(*ticks);
    }

    /// Waits until the display has refreshed `count` times, or `timeout` has gone by: for what was presented to be in
    /// what the window system shows.
    pub(in crate::windowing) fn wait_refreshes(&self, count: u64, timeout: Duration) {
        self.want();

        let (ticks, came) = &*self.count;
        let ticks = ticks.lock().unwrap_or_else(PoisonError::into_inner);
        let until = *ticks + count;
        let _ = came
            .wait_timeout_while(ticks, timeout, |ticks| *ticks < until)
            .unwrap_or_else(PoisonError::into_inner);
    }

    /// The loop took a tick. `waited`: whether a window was waiting for it. A tick that no window waited for stops
    /// the source until one does.
    pub(in crate::windowing) fn ticked(&self, waited: bool) {
        self.queued.store(false, Ordering::Release);

        if !waited && self.running.replace(false) {
            self.source.stop();
        }
    }
}

/// Where the system has no source of ticks: there is no clock.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
struct Source;

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
impl Source {
    fn start(&self) {}

    fn stop(&self) {}
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn source(_: Tick) -> Option<Source> {
    None
}
