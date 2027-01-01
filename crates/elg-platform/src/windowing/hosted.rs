//! The loop that runs the program.
//!
//! [`DesktopLoop`] owns winit's loop and calls a [`Host`] from it: `start` when the loop is up, and a
//! turn from each `about_to_wait`, which is after winit has delivered everything that was waiting, so
//! that a turn sees the events of a batch together, as it did when it pulled them. What a turn
//! answers is winit's control flow: at once, until a time, or until something happens.
//!
//! The windows of the program are made inside the turns, with the loop of the callback that runs
//! them (`ActiveScope`), so that `create_window` returns a window as it did when the platform pumped.

use super::{Handler, Shared, Wake, WinitPlatform};
use crate::{Host, HostStep, NextTurn};
use elg_core::{Error, seconds_now};
use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::process::ExitCode;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};

/// The loop of the window system, which runs a program: made with the platform that the program is given.
pub struct DesktopLoop {
    event_loop: EventLoop<Wake>,
    shared: Rc<Shared>,
    /// The claim on the process's one loop, let go of when the platform and this are both gone.
    _made: Rc<super::Made>,
}

impl DesktopLoop {
    /// Makes the loop and the platform of the program that it will run. There is one to a process, and the
    /// window system lets only the main thread make it.
    pub fn new() -> Result<(Self, WinitPlatform), Error> {
        let (event_loop, platform) = WinitPlatform::make()?;
        let looped = Self {
            event_loop,
            shared: platform.shared.clone(),
            _made: platform._made.clone(),
        };

        Ok((looped, platform))
    }

    /// Runs the loop with `host` in it, until the host says it is over. The result is what the host's
    /// `finish` returned. A panic in the host ends the loop and is raised again here.
    pub fn run(self, host: &mut dyn Host) -> Result<ExitCode, Error> {
        let Self {
            event_loop,
            shared,
            _made,
        } = self;
        let mut handler = HostedHandler {
            inner: Handler(shared),
            host,
            started: false,
            over: false,
            outcome: None,
            panic: None,
        };

        let status = event_loop.run_app(&mut handler);

        if let Some(payload) = handler.panic.take() {
            resume_unwind(payload);
        }

        match (handler.outcome.take(), status) {
            (Some(outcome), _) => outcome,
            (None, Err(error)) => Err(Error::gpu(format!("the event loop failed: {error}"))),
            (None, Ok(())) => Err(Error::gpu("the event loop ended before the program did")),
        }
    }
}

/// winit's handler for a program that the loop runs: what the pumped handler does with events, and a turn
/// of the program where winit is about to wait.
struct HostedHandler<'a> {
    inner: Handler,
    host: &'a mut dyn Host,
    started: bool,
    over: bool,
    outcome: Option<Result<ExitCode, Error>>,
    panic: Option<Box<dyn Any + Send>>,
}

impl HostedHandler<'_> {
    /// Calls the host, in the scope of the loop of this callback. None if it panicked: the loop is ended,
    /// and the panic is raised again when it has returned.
    fn call<R>(
        &mut self,
        event_loop: &ActiveEventLoop,
        what: impl FnOnce(&mut dyn Host) -> R,
    ) -> Option<R> {
        let shared = self.inner.0.clone();
        let _scope = ActiveScope::new(&shared, event_loop);

        match catch_unwind(AssertUnwindSafe(|| what(&mut *self.host))) {
            Ok(result) => Some(result),
            Err(payload) => {
                self.panic = Some(payload);
                self.over = true;

                // What the host holds goes while the loop is there (a window outlived by the loop is a window
                // that is dropped after the system's connection is): a second panic is let go of.
                let _ = catch_unwind(AssertUnwindSafe(|| self.host.abandon()));

                self.inner.0.release();
                event_loop.exit();

                None
            }
        }
    }

    /// The program is over, with `outcome`: nothing of winit is kept past the loop that made it.
    fn end(&mut self, event_loop: &ActiveEventLoop, outcome: Result<ExitCode, Error>) {
        self.over = true;
        self.outcome = Some(outcome);
        self.inner.0.release();

        event_loop.exit();
    }
}

impl ApplicationHandler<Wake> for HostedHandler<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.resumed(event_loop);

        // Once: the desktops resume the loop when it starts and not again.
        if self.started || self.over {
            return;
        }

        self.started = true;

        match self.call(event_loop, |host| host.start()) {
            // The first turn is at once, which is after what was waiting has been delivered.
            Some(Ok(())) => event_loop.set_control_flow(ControlFlow::Poll),
            Some(Err(error)) => self.end(event_loop, Err(error)),
            None => {}
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.inner.new_events(event_loop, cause);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        self.inner.user_event(event_loop, event);
        self.turn_in_modal_loop(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: winit::window::WindowId,
        event: WindowEvent,
    ) {
        let resized = matches!(event, WindowEvent::Resized(_));
        let redraw = matches!(event, WindowEvent::RedrawRequested);

        self.inner.window_event(event_loop, window, event);

        // The window system resizes the window and waits: the frame of the new size is built and shown before it goes
        // on, inside its handling of the change, so that both are seen together.
        if resized
            && self.started
            && !self.over
            && let Some(id) = self.inner.0.in_step(window)
        {
            self.call(event_loop, |host| host.frame_in_step(id));
            self.inner.0.answer_sync_requests();
            self.inner.0.wait_for_refresh();
        } else if redraw {
            self.turn_in_modal_loop(event_loop);
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        // The loop ends on its own account (the system is quitting the program, which is what some of them do)
        // before the program said that it is over: it is taken down while the loop is there. After a run that
        // ended in order there is nothing to do.
        if self.started
            && !self.over
            && let Some(outcome) = self.call(event_loop, |host| host.finish())
        {
            self.end(event_loop, outcome);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.about_to_wait(event_loop);
        self.turn(event_loop);
    }
}

impl HostedHandler<'_> {
    /// While the window system runs a loop of its own (a move or a resize by hand on Windows), winit is never about to
    /// wait, and the program's turns are run as what is delivered comes: a wake (the display's tick, a timer of the
    /// render thread) or a redraw.
    fn turn_in_modal_loop(&mut self, event_loop: &ActiveEventLoop) {
        if self.inner.0.in_modal_loop() {
            self.turn(event_loop);
        }
    }

    /// Runs a turn of the program, as winit is about to wait, or from inside a loop of the window system's own.
    fn turn(&mut self, event_loop: &ActiveEventLoop) {
        if !self.started || self.over {
            return;
        }

        #[cfg(all(target_os = "linux", feature = "webview"))]
        let glib_busy = crate::webview::linux::pump_events();

        let step = self.call(event_loop, |host| host.turn());

        self.inner.0.answer_sync_requests();

        match step {
            Some(HostStep::Next(next)) => {
                #[allow(unused_mut)]
                let mut flow = control_flow_for(next, seconds_now(), Instant::now());
                #[cfg(all(target_os = "linux", feature = "webview"))]
                if crate::webview::linux::has_live_webviews() {
                    let more = glib_busy || crate::webview::linux::pump_events();
                    flow = cap_control_flow_for_glib(flow, more, Instant::now());
                }
                event_loop.set_control_flow(flow);
            }
            Some(HostStep::Finished) => {
                if let Some(outcome) = self.call(event_loop, |host| host.finish()) {
                    self.end(event_loop, outcome);
                }
            }
            None => {}
        }
    }
}

/// What winit does between two turns, for what a turn said: `now` is on the clock of `seconds_now` and
/// `at` is the same moment on winit's.
fn control_flow_for(next: NextTurn, now: f64, at: Instant) -> ControlFlow {
    /// A turn that is due later than this is due when something happens.
    const FAR: f64 = 86_400.0;

    match next {
        NextTurn::Now => ControlFlow::Poll,
        NextTurn::OnEvent => ControlFlow::Wait,
        NextTurn::At(due) => {
            let wait = due - now;

            // A time that is not one is a turn at once: nothing waits for what cannot be said.
            if wait.is_nan() || wait <= 0.0 {
                ControlFlow::Poll
            } else if wait >= FAR {
                ControlFlow::Wait
            } else {
                ControlFlow::WaitUntil(at + Duration::from_secs_f64(wait))
            }
        }
    }
}

/// Caps winit's idle sleep while Linux WebKitGTK views are mounted so GLib/GTK main-context
/// events continue to be pumped promptly without spinning the CPU.
#[cfg(all(target_os = "linux", feature = "webview"))]
fn cap_control_flow_for_glib(flow: ControlFlow, more_pending: bool, now: Instant) -> ControlFlow {
    const MAX_GLIB_WAIT: Duration = Duration::from_millis(8);

    if more_pending {
        return ControlFlow::Poll;
    }

    match flow {
        ControlFlow::Poll => ControlFlow::Poll,
        ControlFlow::Wait => ControlFlow::WaitUntil(now + MAX_GLIB_WAIT),
        ControlFlow::WaitUntil(until) => ControlFlow::WaitUntil(until.min(now + MAX_GLIB_WAIT)),
    }
}

/// For the length of a callback of the loop, the loop of it is where the platform makes windows.
struct ActiveScope<'a> {
    shared: &'a Shared,
}

impl<'a> ActiveScope<'a> {
    fn new(shared: &'a Shared, event_loop: &ActiveEventLoop) -> Self {
        shared.active.set(Some(NonNull::from(event_loop)));

        Self { shared }
    }
}

impl Drop for ActiveScope<'_> {
    fn drop(&mut self) {
        self.shared.active.set(None);
    }
}

impl WinitPlatform {
    /// Makes a window now, with the loop of the callback that is running, which is the only time there is one.
    pub(super) fn make_hosted(
        &mut self,
        id: crate::WindowId,
        desc: &crate::WindowDesc,
    ) -> Result<crate::WindowId, Error> {
        let Some(active) = self.shared.active.get() else {
            return Err(Error::gpu(
                "a window can only be made in a turn that the loop of the window system runs",
            ));
        };

        // SAFETY: the pointer was set from a reference to the loop of the callback that is running, and is
        // cleared when that callback ends (`ActiveScope`); this is on the same thread, inside it, so the
        // loop is there and no one else has it mutably.
        let active = unsafe { active.as_ref() };
        let window = self.shared.make_window(active, id, desc)?;

        self.windows.insert(id, window);

        Ok(id)
    }
}

impl Shared {
    /// Lets go of every window and event, before the loop that made them goes: nothing of winit may
    /// outlive it.
    pub(super) fn release(&self) {
        self.events.borrow_mut().clear();
        self.requests.borrow_mut().clear();
        self.made.borrow_mut().clear();
        self.by_winit.borrow_mut().clear();
        self.windows.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_that_is_due_now_or_at_a_time_that_has_passed_is_run_at_once() {
        let at = Instant::now();

        assert!(matches!(
            control_flow_for(NextTurn::Now, 10.0, at),
            ControlFlow::Poll
        ));
        assert!(matches!(
            control_flow_for(NextTurn::At(9.0), 10.0, at),
            ControlFlow::Poll
        ));
        assert!(matches!(
            control_flow_for(NextTurn::At(f64::NAN), 10.0, at),
            ControlFlow::Poll
        ));
    }

    #[test]
    fn a_turn_that_is_due_later_waits_until_then() {
        let at = Instant::now();

        match control_flow_for(NextTurn::At(10.25), 10.0, at) {
            ControlFlow::WaitUntil(until) => {
                assert_eq!(until - at, Duration::from_millis(250));
            }
            other => panic!("expected to wait until a time, got {other:?}"),
        }
    }

    #[test]
    fn a_turn_with_nothing_due_waits_for_an_event() {
        let at = Instant::now();

        assert!(matches!(
            control_flow_for(NextTurn::OnEvent, 10.0, at),
            ControlFlow::Wait
        ));
        assert!(matches!(
            control_flow_for(NextTurn::At(f64::INFINITY), 10.0, at),
            ControlFlow::Wait
        ));
        assert!(matches!(
            control_flow_for(NextTurn::At(10.0 + 1.0e9), 10.0, at),
            ControlFlow::Wait
        ));
    }
}
