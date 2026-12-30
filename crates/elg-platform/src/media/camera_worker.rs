//! Shared camera worker thread lifecycle and panic boundary for Linux (V4L2), macOS
//! (AVFoundation), and Windows (Media Foundation).

use elg_core::{StackThread, log_warning};
use elg_media::{CameraRequest, EngineHost};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Stack size for camera capture worker threads (system capture APIs can use deep stacks).
const STACK_SIZE: usize = 8 << 20;

/// Reports a camera failure to the host and marks playback stopped.
pub(crate) fn fail_camera(host: &EngineHost, message: String) {
    log_warning(&format!("camera: {message}"));
    // Who sees the error finds a camera that has stopped, which can be started again.
    host.set_playing(false);
    host.set_error(message);
}

struct RunningCamera {
    thread: StackThread,
    stop: Arc<AtomicBool>,
    on_stop: Option<Box<dyn FnOnce()>>,
}

/// Manages the background capture thread for a camera backend: stops any previous run before
/// starting, wraps the worker body in `catch_unwind` so driver panics report cleanly instead of
/// aborting, and signals + joins cleanly on [`stop`](Self::stop) or [`Drop`].
pub(crate) struct CameraWorker {
    request: CameraRequest,
    host: EngineHost,
    running: Option<RunningCamera>,
}

impl CameraWorker {
    pub(crate) fn new(request: CameraRequest, host: EngineHost) -> Self {
        Self {
            request,
            host,
            running: None,
        }
    }

    /// Starts a new capture worker thread. `setup` runs on the calling thread and returns
    /// `(on_stop_hook, thread_body)`.
    pub(crate) fn start_with<F>(
        &mut self,
        setup: impl FnOnce(CameraRequest, EngineHost, Arc<AtomicBool>) -> (Option<Box<dyn FnOnce()>>, F),
    ) where
        F: FnOnce() + Send + 'static,
    {
        self.stop();

        let stop = Arc::new(AtomicBool::new(false));
        let (on_stop, body) = setup(self.request.clone(), self.host.clone(), stop.clone());
        let host_for_panic = self.host.clone();
        let thread = StackThread::spawn(STACK_SIZE, move || {
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));

            if ran.is_err() {
                fail_camera(
                    &host_for_panic,
                    "the camera stopped unexpectedly".to_owned(),
                );
            }
        });

        match thread {
            Ok(thread) => {
                self.running = Some(RunningCamera {
                    thread,
                    stop,
                    on_stop,
                });
            }
            Err(error) => fail_camera(&self.host, format!("can't start the camera: {error}")),
        }
    }

    /// Signals the active worker thread to stop, runs its optional unblock hook, and joins it.
    pub(crate) fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.stop.store(true, Ordering::Release);

            if let Some(on_stop) = running.on_stop {
                on_stop();
            }

            let _ = running.thread.join();
        }
    }
}

impl Drop for CameraWorker {
    fn drop(&mut self) {
        self.stop();
    }
}
