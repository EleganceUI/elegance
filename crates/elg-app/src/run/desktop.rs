//! A run that the loop of the window system runs: a desktop's `App::run`.
//!
//! winit calls the program, and the program says when it wants to be called again; the turn is the same as
//! the one that waited for events, with the waiting done by the loop (`Pacing::Driven`).

use super::*;
use elg_platform::{Host, HostStep};

/// An app on the loop of the window system. The run is made in `start`, because that is when windows
/// can be made, and ends in `finish`, while the loop still runs.
pub(crate) struct DesktopHost<'a> {
    app: &'a App,
    /// What the run is made of, until `start`.
    parts: Option<(Box<dyn Platform>, Box<dyn Backend>)>,
    started: Option<Started<'a>>,
}

/// A run and what it changed in the process: the run is dropped first, then the session.
struct Started<'a> {
    run: Run<'a>,
    session: Session,
}

impl<'a> DesktopHost<'a> {
    pub(crate) fn new(
        app: &'a App,
        platform: Box<dyn Platform>,
        backend: Box<dyn Backend>,
    ) -> Self {
        Self {
            app,
            parts: Some((platform, backend)),
            started: None,
        }
    }
}

impl Host for DesktopHost<'_> {
    fn start(&mut self) -> Result<(), Error> {
        let (platform, backend) = self
            .parts
            .take()
            .ok_or_else(|| Error::new(ErrorKind::Usage, "the run was started twice"))?;

        let (session, run) = begin(AppRef::Borrowed(self.app), platform, backend)?;

        self.started = Some(Started { run, session });

        Ok(())
    }

    fn turn(&mut self) -> HostStep {
        let Some(started) = self.started.as_mut() else {
            return HostStep::Finished;
        };

        let next = started.run.turn(Pacing::Driven);

        if started.run.quit {
            HostStep::Finished
        } else {
            HostStep::Next(next)
        }
    }

    fn frame_in_step(&mut self, window: elg_platform::WindowId) {
        if let Some(started) = self.started.as_mut() {
            started.run.frame_in_step(window);
        }
    }

    fn abandon(&mut self) {
        // The run is dropped, which takes it down in order, windows included, as a run that panics always is.
        self.started = None;
    }

    fn finish(&mut self) -> Result<ExitCode, Error> {
        let Some(Started { run, session }) = self.started.take() else {
            return Err(Error::new(ErrorKind::Usage, "the run has not started"));
        };

        let result = run.finish();

        drop(session);

        result
    }
}
