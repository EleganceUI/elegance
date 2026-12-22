//! A run that a host takes a turn at a time, because the host does the waiting: a page, where nothing
//! may block, and the browser calls the program when something happens.

use super::*;

/// What one step of a stepped run came to.
pub enum Step {
    /// The run goes on; this says when to take the next step.
    Next(NextTurn),
    /// The run is over, as the call of `App::run` would have ended with.
    Finished(Result<ExitCode, Error>),
}

/// A run of an app that its host takes a turn at a time, as [`Step::Next`] says: at once, at a time,
/// or when something happened (a waker of the platform, or an event it has).
pub struct SteppedRun {
    // Dropped in this order: the run, and then what it changed in the process.
    run: Option<Run<'static>>,
    _session: Option<Session>,
    _running: Option<RunningFlag>,
}

/// Puts back the flag that says the app is running.
struct RunningFlag(Rc<App>);

impl Drop for RunningFlag {
    fn drop(&mut self) {
        self.0.running.set(false);
    }
}

impl App {
    /// Opens the windows of the app and draws their first frames, and returns the run for the host to
    /// step. It is what [`run_with`](Self::run_with) does before its loop, for a host that has a loop
    /// of its own: the platform may not wait ([`Platform::can_wait`]), and the backend may draw on the
    /// thread of the host ([`InlineBackend`](crate::InlineBackend)).
    ///
    /// It does not look for system fonts: the app brings the fonts that text is laid out with.
    pub fn start_stepped(
        self,
        platform: Box<dyn Platform>,
        backend: Box<dyn Backend>,
    ) -> Result<SteppedRun, Error> {
        let app = Rc::new(self);

        app.running.set(true);

        let running = RunningFlag(app.clone());
        let (session, run) = begin(AppRef::Shared(app), platform, backend)?;

        Ok(SteppedRun {
            run: Some(run),
            _session: Some(session),
            _running: Some(running),
        })
    }
}

impl SteppedRun {
    /// How many calls of the mailbox to the renderer could wait, which none of a hosted run may:
    /// nothing in a page can. Tests expect it to be 0 after any number of steps.
    #[doc(hidden)]
    pub fn blocked_waits(&self) -> u64 {
        self.run
            .as_ref()
            .map_or(0, |run| run.mailbox.blocked_waits())
    }

    /// Takes one turn of the run: events are handled, queued work and timers that are due are run,
    /// and a frame is posted and drawn for each window that needs one. Nothing waits. When the run
    /// ends, in this turn, the result is what `App::run` would have returned; steps after that say so.
    pub fn step(&mut self) -> Step {
        let Some(run) = self.run.as_mut() else {
            return Step::Finished(Err(Error::new(ErrorKind::Usage, "the run has ended")));
        };

        let next = run.turn(Pacing::Hosted);

        if run.quit {
            let run = self.run.take().expect("the run is there");
            let result = run.finish();

            self._session = None;
            self._running = None;

            return Step::Finished(result);
        }

        Step::Next(next)
    }
}
