//! Catching, reporting and handling panics that escape app code.
//!
//! App code is anything the app supplies and Elegance calls: bodies, effects, handlers, tasks,
//! timer actions and so on. A panic is the Rust form of an exception. While an app runs
//! (between [`begin_app_errors`] and [`end_app_errors`]) such a panic is logged, queued for the
//! app's error handler, and the run goes on. Outside a run it propagates to the caller.
//!
//! The state is per thread, because it belongs to the UI thread.

use crate::{AppCode, Error, ErrorAction, log_error};
use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

/// Payload for a panic that stands for running out of memory. Reports of it end the run whatever
/// the error handler says, and never reach the handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutOfMemory;

/// A panic that escaped app code.
pub struct AppException {
    payload: Box<dyn Any + Send>,
}

impl AppException {
    /// Wraps the payload of a caught panic.
    pub fn new(payload: Box<dyn Any + Send>) -> Self {
        Self { payload }
    }

    /// The message of the panic, or a note that its type is unknown.
    pub fn message(&self) -> String {
        if let Some(error) = self.payload.downcast_ref::<Error>() {
            error.message().to_owned()
        } else if let Some(text) = self.payload.downcast_ref::<&'static str>() {
            (*text).to_owned()
        } else if let Some(text) = self.payload.downcast_ref::<String>() {
            text.clone()
        } else if self.is_out_of_memory() {
            "out of memory".to_owned()
        } else {
            "unknown exception".to_owned()
        }
    }

    /// A name for the type of the payload.
    pub fn type_name(&self) -> &'static str {
        if let Some(error) = self.payload.downcast_ref::<Error>() {
            match error.kind() {
                crate::ErrorKind::Resource => "ResourceError",
                crate::ErrorKind::Gpu => "GpuError",
                crate::ErrorKind::Platform => "PlatformError",
                crate::ErrorKind::Usage => "UsageError",
            }
        } else if self.payload.is::<&'static str>() || self.payload.is::<String>() {
            "panic"
        } else if self.is_out_of_memory() {
            "OutOfMemory"
        } else {
            "unknown type"
        }
    }

    /// The payload as an [`Error`], when it is one.
    pub fn as_error(&self) -> Option<&Error> {
        self.payload.downcast_ref()
    }

    /// Whether the payload is [`OutOfMemory`].
    pub fn is_out_of_memory(&self) -> bool {
        self.payload.is::<OutOfMemory>()
    }

    /// A copy of `payload` that reads the same, for rethrowing one failure more than once. Types
    /// that cannot be copied become an "unknown exception" message.
    pub fn duplicate_payload(payload: &(dyn Any + Send)) -> Box<dyn Any + Send> {
        if let Some(error) = payload.downcast_ref::<Error>() {
            Box::new(error.clone())
        } else if let Some(text) = payload.downcast_ref::<&'static str>() {
            Box::new(*text)
        } else if let Some(text) = payload.downcast_ref::<String>() {
            Box::new(text.clone())
        } else if payload.is::<OutOfMemory>() {
            Box::new(OutOfMemory)
        } else {
            Box::new("unknown exception".to_owned())
        }
    }

    /// Gives the payload back, for rethrowing with [`resume_unwind`].
    pub fn into_payload(self) -> Box<dyn Any + Send> {
        self.payload
    }
}

struct Report {
    exception: AppException,
    code: AppCode,
}

struct Streak {
    code: AppCode,
    message: String,
    frame: u64,
    times: u32,
}

#[derive(Default)]
struct State {
    reporting: bool,
    handling: bool,
    stopped: bool,
    reports: VecDeque<Report>,
    fatal: Option<AppException>,
    quit: Option<AppException>,
    frame: u64,
    streak: Option<Streak>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|state| f(&mut state.borrow_mut()))
}

/// Starts collecting reports for one app run.
pub fn begin_app_errors() {
    with(|s| {
        *s = State {
            reporting: true,
            ..State::default()
        }
    });
}

/// Ends the collection started by [`begin_app_errors`] and drops what is left.
pub fn end_app_errors() {
    end_streak();
    with(|s| *s = State::default());
}

/// Whether an app run is collecting reports.
pub fn reporting_app_errors() -> bool {
    with(|s| s.reporting)
}

/// Whether any app errors or fatal panics are queued and waiting for [`handle_app_errors`].
pub fn has_app_errors() -> bool {
    with(|s| !s.reports.is_empty() || s.fatal.is_some() || s.quit.is_some())
}

/// Logs how often the current streak repeated, if it did, and forgets it.
fn end_streak() {
    if let Some(streak) = with(|s| s.streak.take())
        && streak.times > 1
    {
        log_error(&format!(
            "{} threw \"{}\" {} times in a row",
            streak.code.describe(),
            streak.message,
            streak.times
        ));
    }
}

/// Call once per frame: a streak that skipped a whole frame ends.
pub fn app_frame_ended() {
    let stale = with(|s| {
        s.frame += 1;
        s.streak
            .as_ref()
            .is_some_and(|streak| s.frame - streak.frame > 1)
    });
    if stale {
        end_streak();
    }
}

/// Reports a panic that escaped `code`.
///
/// Outside an app run the panic is resumed so it reaches the caller. During a run it is logged
/// and, unless it only repeats the one before, queued for [`handle_app_errors`].
pub fn report_app_exception(exception: AppException, code: AppCode) {
    if !reporting_app_errors() {
        resume_unwind(exception.into_payload());
    }
    let message = exception.message();
    // An out-of-memory report always counts: it must reach `fatal` even right after a repeat.
    let repeated = !exception.is_out_of_memory()
        && with(|s| {
            let frame = s.frame;
            match &mut s.streak {
                Some(streak)
                    if streak.code == code
                        && streak.message == message
                        && frame - streak.frame <= 1 =>
                {
                    streak.times += 1;
                    streak.frame = frame;
                    true
                }
                _ => false,
            }
        });
    if repeated {
        return;
    }
    end_streak();
    log_error(&format!(
        "{} threw {}: {message}",
        code.describe(),
        exception.type_name()
    ));
    with(|s| {
        s.streak = Some(Streak {
            code,
            message,
            frame: s.frame,
            times: 1,
        });
        if exception.is_out_of_memory() {
            s.fatal.get_or_insert(exception);
        } else if !s.handling && !s.stopped {
            s.reports.push_back(Report { exception, code });
        }
    });
}

/// Runs `work` as app code of kind `code`. Returns whether it finished without panicking; a
/// panic is reported with [`report_app_exception`] (so it propagates outside a run).
pub fn run_app_code(code: AppCode, work: impl FnOnce()) -> bool {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(()) => true,
        Err(payload) => {
            report_app_exception(AppException::new(payload), code);
            false
        }
    }
}

/// Gives each queued report to `handler`, oldest first.
///
/// Returns the exception that ends the run, if any: an out-of-memory one, else the one the
/// handler answered [`ErrorAction::Quit`] for. After a quit the handler hears nothing more, and
/// what the handler itself panics with is only logged.
pub fn handle_app_errors(
    handler: &mut dyn FnMut(&AppException, AppCode) -> ErrorAction,
) -> Option<AppException> {
    loop {
        let report = with(|s| {
            if s.stopped {
                s.reports.clear();
                None
            } else {
                s.reports.pop_front()
            }
        });
        let Some(report) = report else { break };
        with(|s| s.handling = true);
        let answer = catch_unwind(AssertUnwindSafe(|| handler(&report.exception, report.code)));
        match answer {
            Ok(ErrorAction::Resume) => {}
            Ok(ErrorAction::Quit) => with(|s| {
                s.stopped = true;
                s.reports.clear();
                s.quit = Some(report.exception);
            }),
            Err(payload) => report_app_exception(AppException::new(payload), AppCode::Callback),
        }
        with(|s| s.handling = false);
    }
    with(|s| s.fatal.take().or_else(|| s.quit.take()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::throw_usage;

    fn collect(handler_answer: ErrorAction) -> (Vec<(String, AppCode)>, Option<AppException>) {
        let mut heard = Vec::new();
        let ended = handle_app_errors(&mut |exception, code| {
            heard.push((exception.message(), code));
            handler_answer
        });
        (heard, ended)
    }

    #[test]
    fn outside_a_run_what_escapes_app_code_goes_on_to_the_caller() {
        let caught = catch_unwind(|| {
            run_app_code(AppCode::Effect, || throw_usage("outside"));
        });
        assert_eq!(
            caught
                .unwrap_err()
                .downcast_ref::<Error>()
                .unwrap()
                .message(),
            "outside"
        );
    }

    #[test]
    fn the_error_handler_can_end_the_run_and_then_hears_nothing_more() {
        begin_app_errors();
        run_app_code(AppCode::EventHandler, || throw_usage("one"));
        run_app_code(AppCode::Timer, || throw_usage("two"));
        let (heard, ended) = collect(ErrorAction::Quit);
        assert_eq!(heard, [("one".to_owned(), AppCode::EventHandler)]);
        assert_eq!(ended.unwrap().message(), "one");
        run_app_code(AppCode::Task, || throw_usage("three"));
        let (heard, ended) = collect(ErrorAction::Resume);
        assert!(heard.is_empty() && ended.is_none());
        end_app_errors();
    }

    #[test]
    fn what_the_error_handler_panics_with_is_only_logged() {
        begin_app_errors();
        run_app_code(AppCode::Body, || throw_usage("first"));
        let mut calls = 0;
        let ended = handle_app_errors(&mut |_, _| {
            calls += 1;
            throw_usage("handler failed")
        });
        assert_eq!(calls, 1);
        assert!(ended.is_none());
        assert!(!with(|s| s
            .reports
            .iter()
            .any(|r| r.exception.message() == "handler failed")));
        end_app_errors();
    }

    #[test]
    fn running_out_of_memory_ends_the_run_without_the_handler() {
        begin_app_errors();
        run_app_code(AppCode::Body, || std::panic::panic_any(OutOfMemory));
        let (heard, ended) = collect(ErrorAction::Resume);
        assert!(heard.is_empty());
        assert!(ended.unwrap().is_out_of_memory());
        end_app_errors();
    }

    #[test]
    fn the_same_error_in_consecutive_frames_is_reported_once_and_again_after_a_quiet_frame() {
        begin_app_errors();
        let report = |message: &'static str, code: AppCode| {
            report_app_exception(AppException::new(Box::new(message)), code);
        };
        report("broken", AppCode::Body);
        report("broken", AppCode::Body); // the same frame
        app_frame_ended();
        report("broken", AppCode::Body); // the next frame
        app_frame_ended();
        report("broken", AppCode::Effect); // other code
        report("other", AppCode::Body); // another message
        app_frame_ended();
        app_frame_ended(); // a frame without it ends the streak
        report("other", AppCode::Body);
        let (heard, ended) = collect(ErrorAction::Resume);
        assert!(ended.is_none());
        let messages: Vec<&str> = heard.iter().map(|(m, _)| m.as_str()).collect();
        let codes: Vec<AppCode> = heard.iter().map(|(_, c)| *c).collect();
        assert_eq!(messages, ["broken", "broken", "other", "other"]);
        assert_eq!(
            codes,
            [AppCode::Body, AppCode::Effect, AppCode::Body, AppCode::Body]
        );
        end_app_errors();
    }

    #[test]
    fn running_out_of_memory_right_after_a_repeat_still_ends_the_run() {
        begin_app_errors();
        run_app_code(AppCode::Body, || throw_usage("out of memory"));
        run_app_code(AppCode::Body, || std::panic::panic_any(OutOfMemory));
        let (_, ended) = collect(ErrorAction::Resume);
        assert!(ended.unwrap().is_out_of_memory());
        end_app_errors();
    }

    #[test]
    fn exceptions_know_their_message_and_type() {
        let text = AppException::new(Box::new("plain"));
        assert_eq!(
            (text.message().as_str(), text.type_name()),
            ("plain", "panic")
        );
        let usage = AppException::new(Box::new(Error::usage("misuse")));
        assert_eq!(
            (usage.message().as_str(), usage.type_name()),
            ("misuse", "UsageError")
        );
        let other = AppException::new(Box::new(7_u8));
        assert_eq!(other.message(), "unknown exception");
    }
}
