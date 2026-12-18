//! The accent colour of the system, as views read it: a state that the app keeps up to date, so a view that
//! reads it is drawn again when it changes.
//!
//! The system is asked at the start of a run, when a window of the app gets the keyboard focus (the
//! user may have changed the accent in the settings meanwhile) and when the system theme changes.
//! The answer can take a while (on Linux it is a call to the desktop portal), so asking does not wait:
//! the state has the answer when it comes. A burst of those events asks once.

use elg_paint::Color;
use elg_platform::Platform;
use elg_reactive::{State, without_scope};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

thread_local! {
    /// What views read, and whether the system has been asked and not yet answered. They belong to the
    /// UI thread, and the state to no scope, so that a read in a view depends on it.
    static ACCENT: Accent = Accent {
        color: without_scope(|| State::new(None)),
        asked: Cell::new(false),
    };
}

struct Accent {
    color: State<Option<Color>>,
    asked: Cell<bool>,
}

/// The accent colour of the system: the colour the user chose in its settings for the highlights of
/// controls, `None` where the system has none or does not say (and until its answer has come, which
/// is soon after the app starts). While an app runs it is kept up to date, and a view that reads it
/// is drawn again when it changes; when none runs it is what was last known. It is not the tint of
/// the controls, which is the accent of the theme: an app uses it as it likes, with
/// `.tint(system_accent_color())` for one.
pub fn system_accent_color() -> Option<Color> {
    ACCENT.with(|accent| accent.color.get())
}

/// A run begins: nothing is waited for that an earlier run asked.
pub(crate) fn begin_run() {
    ACCENT.with(|accent| accent.asked.set(false));
}

/// Where the answer of one question goes: at once when the platform gives it before it returns from
/// the question (it need not wait for the system), or as a task of the UI thread when it comes later
/// from wherever it was read.
enum Answer {
    /// The question is being asked.
    Asking,
    /// Answered while it was asked.
    Early(Option<Color>),
    /// The question has been asked, and the answer will be posted.
    Later,
}

/// Asks the system for its accent colour unless that was asked and has not been answered, and has
/// the state take what it says.
pub(crate) fn refresh(platform: &dyn Platform) {
    if ACCENT.with(|accent| accent.asked.replace(true)) {
        return;
    }

    let slot = Arc::new(Mutex::new(Answer::Asking));
    let given = slot.clone();

    platform.request_accent_color(Box::new(move |color| {
        let mut slot = given.lock().unwrap_or_else(|e| e.into_inner());

        if matches!(*slot, Answer::Asking) {
            *slot = Answer::Early(color);

            return;
        }

        drop(slot);

        // Taken in on the UI thread, whichever thread has the answer, and kept if the app ends first
        // (it is the app's task, which the next run does not drop).
        elg_core::post_to_ui_thread(move || apply(color));
    }));

    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());

    if let Answer::Early(color) = std::mem::replace(&mut *slot, Answer::Later) {
        drop(slot);
        apply(color);
    }
}

/// Has the state take the answer, and the next question be asked.
fn apply(color: Option<Color>) {
    ACCENT.with(|accent| {
        accent.asked.set(false);

        // Only a change tells the views.
        if accent.color.peek() != color {
            accent.color.set(color);
        }
    });
}
