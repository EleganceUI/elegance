//! Shared command-channel worker shell and atomic playback state for thread-owned video engines
//! (AVFoundation on macOS and Media Foundation on Windows).

use elg_media::VideoEngine;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

/// Commands sent from the UI thread to a video playback worker thread.
pub(crate) enum VideoCommand {
    Play,
    Pause,
    Seek(f64),
    Volume(f32),
    Muted(bool),
    Looping(bool),
    Stop,
}

/// Atomic playback state shared between a [`VideoWorker`] handle and its worker thread.
pub(crate) struct VideoShared {
    position: AtomicU64,
    duration: AtomicU64,
    ended: AtomicBool,
    #[cfg(target_os = "macos")]
    notified_end: AtomicBool,
}

impl VideoShared {
    pub(crate) fn new(initial_position: f64) -> Self {
        Self {
            position: AtomicU64::new(initial_position.to_bits()),
            duration: AtomicU64::new(0.0_f64.to_bits()),
            ended: AtomicBool::new(false),
            #[cfg(target_os = "macos")]
            notified_end: AtomicBool::new(false),
        }
    }

    pub(crate) fn position(&self) -> Option<f64> {
        let value = f64::from_bits(self.position.load(Ordering::Acquire));

        value.is_finite().then_some(value)
    }

    pub(crate) fn set_position(&self, seconds: f64) {
        self.position.store(seconds.to_bits(), Ordering::Release);
    }

    pub(crate) fn duration(&self) -> f64 {
        f64::from_bits(self.duration.load(Ordering::Acquire))
    }

    pub(crate) fn set_duration(&self, seconds: f64) {
        self.duration.store(seconds.to_bits(), Ordering::Release);
    }

    pub(crate) fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    pub(crate) fn set_ended(&self, ended: bool) {
        self.ended.store(ended, Ordering::Release);
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn swap_ended(&self, ended: bool) -> bool {
        self.ended.swap(ended, Ordering::AcqRel)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn set_notified_end(&self, notified: bool) {
        self.notified_end.store(notified, Ordering::Release);
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn swap_notified_end(&self, notified: bool) -> bool {
        self.notified_end.swap(notified, Ordering::AcqRel)
    }
}

/// Waits up to `wait` for a command on `rx`, then drains any additional queued commands.
/// Returns `false` if [`VideoCommand::Stop`] was received, the channel disconnected, or
/// `on_command` returned `false`.
pub(crate) fn drain_commands(
    rx: &mpsc::Receiver<VideoCommand>,
    wait: Duration,
    mut on_command: impl FnMut(VideoCommand) -> bool,
) -> bool {
    match rx.recv_timeout(wait) {
        Ok(command) => {
            if matches!(command, VideoCommand::Stop) || !on_command(command) {
                return false;
            }
            while let Ok(command) = rx.try_recv() {
                if matches!(command, VideoCommand::Stop) || !on_command(command) {
                    return false;
                }
            }

            true
        }
        Err(mpsc::RecvTimeoutError::Timeout) => true,
        Err(mpsc::RecvTimeoutError::Disconnected) => false,
    }
}

/// Handle to a thread-owned video engine: implements [`VideoEngine`] by validating inputs and
/// forwarding commands to its worker thread, and stops/joins cleanly on [`Drop`].
pub(crate) struct VideoWorker {
    debug_name: &'static str,
    url: String,
    commands: mpsc::Sender<VideoCommand>,
    shared: Arc<VideoShared>,
    eager_seek_position: bool,
    thread: Option<JoinHandle<()>>,
}

impl VideoWorker {
    pub(crate) fn spawn(
        debug_name: &'static str,
        url: &str,
        shared: Arc<VideoShared>,
        eager_seek_position: bool,
        run: impl FnOnce(mpsc::Receiver<VideoCommand>) + Send + 'static,
    ) -> Result<Self, String> {
        let (commands, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("Elegance video".to_owned())
            .spawn(move || run(rx))
            .map_err(|error| format!("can't play {url}: {error}"))?;

        Ok(Self {
            debug_name,
            url: url.to_owned(),
            commands,
            shared,
            eager_seek_position,
            thread: Some(thread),
        })
    }

    fn send(&self, command: VideoCommand) {
        let _ = self.commands.send(command);
    }
}

impl Drop for VideoWorker {
    fn drop(&mut self) {
        self.send(VideoCommand::Stop);

        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl VideoEngine for VideoWorker {
    fn play(&mut self) {
        if self.eager_seek_position {
            self.shared.set_ended(false);
        }
        self.send(VideoCommand::Play);
    }

    fn pause(&mut self) {
        self.send(VideoCommand::Pause);
    }

    fn seek(&mut self, seconds: f64) {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };

        if self.eager_seek_position {
            self.shared.set_ended(false);
            self.shared.set_position(seconds);
        }
        self.send(VideoCommand::Seek(seconds));
    }

    fn set_volume(&mut self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };

        self.send(VideoCommand::Volume(volume));
    }

    fn set_muted(&mut self, muted: bool) {
        self.send(VideoCommand::Muted(muted));
    }

    fn set_looping(&mut self, looping: bool) {
        self.send(VideoCommand::Looping(looping));
    }

    fn position(&self) -> Option<f64> {
        if self.shared.ended() {
            return Some(self.shared.duration());
        }

        self.shared.position()
    }
}

impl std::fmt::Debug for VideoWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct(self.debug_name)
            .field("url", &self.url)
            .finish()
    }
}
