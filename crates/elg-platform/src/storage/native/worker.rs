//! A thread that does one thing after the other, for what the UI thread must not wait for.

use elg_core::ui_tasks::run_foreign_callback;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send>;

/// Runs jobs in the order they were given, on a thread that is started with the first and ends when this is dropped
/// and the last of them is done.
pub struct Worker {
    name: &'static str,
    sender: OnceLock<Mutex<Sender<Job>>>,
}

impl Worker {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            sender: OnceLock::new(),
        }
    }

    /// Runs `job`, or drops it where no thread can be started.
    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        let sender = self.sender.get_or_init(|| {
            let (sender, jobs) = channel::<Job>();
            let started = std::thread::Builder::new()
                .name(self.name.to_owned())
                .spawn(move || {
                    while let Ok(job) = jobs.recv() {
                        // Code of the app can be a part of a job. The jobs after it are still done.
                        run_foreign_callback(job);
                    }
                });

            if let Err(error) = started {
                elg_core::log_warning(&format!("storage: can't start its thread: {error}"));
            }

            Mutex::new(sender)
        });

        let _ = sender
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(Box::new(job));
    }
}
