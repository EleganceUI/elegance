//! The thread that talks to the bus, so that the UI thread never waits for it.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use zbus::blocking::Connection;

/// What a job gets: the session bus, if it could be reached.
pub struct Bus {
    connection: Option<Connection>,
    tried: bool,
}

impl Bus {
    /// The connection to the session bus, made the first time it is asked for. None where there is
    /// no bus.
    pub fn connection(&mut self) -> Option<&Connection> {
        if !self.tried {
            self.tried = true;
            self.connection = Connection::session().ok();

            if self.connection.is_none() {
                elg_core::log_warning(
                    "desktop: there is no session bus, so there are no desktop services",
                );
            }
        }

        self.connection.as_ref()
    }
}

type Job = Box<dyn FnOnce(&mut Bus) + Send>;

/// Runs jobs one after the other, in the order they were given, on a thread of its own that is
/// started with the first.
pub struct Worker {
    sender: OnceLock<Mutex<Sender<Job>>>,
}

impl Worker {
    pub fn new() -> Self {
        Self {
            sender: OnceLock::new(),
        }
    }

    pub fn run(&self, job: impl FnOnce(&mut Bus) + Send + 'static) {
        let sender = self.sender.get_or_init(|| {
            let (sender, jobs) = channel::<Job>();

            let started = std::thread::Builder::new()
                .name("Elegance desktop".to_owned())
                .spawn(move || {
                    let mut bus = Bus {
                        connection: None,
                        tried: false,
                    };

                    // Until the worker is dropped, which closes the channel.
                    while let Ok(job) = jobs.recv() {
                        job(&mut bus);
                    }
                });

            if started.is_err() {
                elg_core::log_warning("desktop: can't start the thread of the desktop services");
            }

            Mutex::new(sender)
        });

        let _ = sender
            .lock()
            .expect("the jobs of the desktop")
            .send(Box::new(job));
    }
}
