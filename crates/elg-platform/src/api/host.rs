//! A program that the loop of the window system runs, a turn at a time.
//!
//! Where the window system owns the thread (winit's `run_app`), the program cannot wait for an event
//! itself: the loop calls it, and it says when it wants to be called again. The page's scheduler is the
//! same thing on the web. The loop is made by [`system_desktop`](crate::system_desktop) and is not
//! run until the program has the platform that goes with it.

use crate::NextTurn;
use elg_core::Error;
use std::process::ExitCode;

/// What the loop of the window system runs. Its methods are called on the main thread, from the
/// callbacks of the loop, in this order: `start` once, `turn` any number of times, `finish` once.
pub trait Host {
    /// The loop is up and windows can be made: opens the windows of the program. An error ends the run
    /// with it, and `finish` is not called.
    fn start(&mut self) -> Result<(), Error>;

    /// One turn: what happened since the last is handled, and what is due is done. Nothing in it waits for
    /// an event. Says when the next is due, or that the program is over.
    fn turn(&mut self) -> HostStep;

    /// The program is over (a turn said so): takes everything down, windows and platform included, while
    /// the loop still runs. The run ends with what this returns.
    fn finish(&mut self) -> Result<ExitCode, Error>;

    /// A call of the host panicked, so `finish` cannot be called: lets go of what the host holds, windows and
    /// platform included, without calling the program's code, while the loop is still there. The panic is raised
    /// again when the loop has ended.
    fn abandon(&mut self) {}

    /// The window system changed `window` (gave it a new size) and goes on only once this returns: a frame of the
    /// window as it is now is to be built and shown before then, so that the change and the frame are seen together.
    /// Called from inside the window system's handling of the change, where a turn is not; what happened since the
    /// last turn is known (the change among it). By default nothing is done, and the next turn builds the frame.
    fn frame_in_step(&mut self, _window: crate::WindowId) {}
}

/// What a turn of a [`Host`] came to.
pub enum HostStep {
    /// The program goes on; this says when the next turn is due.
    Next(NextTurn),
    /// The program is over.
    Finished,
}

/// What runs a loop with a host in it, which is made with the loop.
type RunLoop = Box<dyn FnOnce(&mut dyn Host) -> Result<ExitCode, Error>>;

/// The loop of the window system, made on the main thread and not run yet.
pub struct SystemLoop {
    run: RunLoop,
}

impl SystemLoop {
    /// A loop that `run` is: what the window system's loop does with a host. Made by the platform of each system;
    /// public for a test that runs a host the way a loop does.
    #[doc(hidden)]
    pub fn new(run: impl FnOnce(&mut dyn Host) -> Result<ExitCode, Error> + 'static) -> Self {
        Self { run: Box::new(run) }
    }

    /// Runs the loop, with `host` running in it, until the host says that it is over. Panics in the
    /// host end the loop, and are raised again from here.
    pub fn run(self, host: &mut dyn Host) -> Result<ExitCode, Error> {
        (self.run)(host)
    }
}
