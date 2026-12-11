//! What the system provides for cameras, and how an app's `Camera` reaches it.
//!
//! The code that talks to the system's camera lives in a platform crate, which installs a
//! [`MediaBackend`] once with [`set_media_backend`]. This crate only holds the interface, so that
//! it has no operating system code of its own.

use crate::feed::FeedSender;
use crate::remote::RemoteSetter;
use std::sync::{Arc, OnceLock};

/// A camera the system has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraDevice {
    /// What [`CameraOptions::device_id`](crate::CameraOptions::device_id) takes.
    pub id: String,
    /// As the system shows it.
    pub name: String,
}

/// The camera to capture from and the size asked for; the camera's closest mode is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraRequest {
    /// Empty for the first camera.
    pub device_id: String,
    pub width: u32,
    pub height: u32,
}

/// What an engine tells the app, from any thread: its frames, and what the views show of it.
#[derive(Clone, Debug)]
pub struct EngineHost {
    pub(crate) frames: FeedSender,
    pub(crate) playing: RemoteSetter<bool>,
    pub(crate) error: RemoteSetter<String>,
    /// Only a video has them: a camera has no length.
    pub(crate) ready: Option<RemoteSetter<bool>>,
    pub(crate) duration: Option<RemoteSetter<f64>>,
}

impl EngineHost {
    /// Where the engine pushes the frames it captures.
    pub fn frames(&self) -> &FeedSender {
        &self.frames
    }

    /// Says whether it is capturing. An engine says `false` when it stops by itself; `true` is
    /// known to the camera when it asked for the start.
    pub fn set_playing(&self, playing: bool) {
        self.playing.set(playing);
    }

    /// Says what is wrong, or an empty text when nothing is.
    pub fn set_error(&self, error: impl Into<String>) {
        self.error.set(error.into());
    }

    /// Says that the duration and the size of a video are known.
    pub fn set_ready(&self) {
        if let Some(ready) = &self.ready {
            ready.set(true);
        }
    }

    /// Says how long a video is, in seconds.
    pub fn set_duration(&self, seconds: f64) {
        if let Some(duration) = &self.duration {
            duration.set(seconds);
        }
    }
}

/// A camera as the system captures it. It is made and used on the UI thread, and the thread that
/// captures is its own: it pushes frames and reports through the [`EngineHost`] it was given.
pub trait CameraEngine {
    /// Opens the device and starts capturing, on a thread of its own. Failures go to the host's
    /// `set_error`, with `set_playing(false)`.
    fn start(&mut self);

    /// Stops capturing and returns when the capture thread has ended, so that nothing is pushed
    /// afterwards.
    fn stop(&mut self);
}

/// A video as the system plays it. It is made and used on the UI thread; what decodes and plays
/// runs on threads of its own, which push frames and report through the [`EngineHost`] given to it.
/// It opens the video when it is made, and is paused at the start.
pub trait VideoEngine {
    fn play(&mut self);

    fn pause(&mut self);

    /// Moves to `seconds` from the start, a number from 0 to the length.
    fn seek(&mut self, seconds: f64);

    /// The volume, from 0 to 1.
    fn set_volume(&mut self, volume: f32);

    fn set_muted(&mut self, muted: bool);

    /// Whether playing past the end starts over, which the engine does by itself. Where it does
    /// not, it says through the host that it is no longer playing.
    fn set_looping(&mut self, looping: bool);

    /// Where it is, in seconds, which the player reads about ten times a second while it plays.
    fn position(&self) -> Option<f64>;
}

/// The operating system's part of the media of an app.
pub trait MediaBackend: Send + Sync {
    /// The cameras there are, none when there are none or the system has no cameras.
    fn cameras(&self) -> Vec<CameraDevice> {
        Vec::new()
    }

    /// A camera engine for `request`, which does nothing until it is started. An error says why
    /// this system has no cameras.
    fn open_camera(
        &self,
        request: &CameraRequest,
        host: EngineHost,
    ) -> Result<Box<dyn CameraEngine>, String> {
        let _ = (request, host);

        Err(NO_CAMERAS.to_owned())
    }

    /// An engine that plays the video at `source`, a file's full path or an `http` or `https` URL.
    /// An error says why this system cannot play videos.
    fn open_video(&self, source: &str, host: EngineHost) -> Result<Box<dyn VideoEngine>, String> {
        let _ = (source, host);

        Err(NO_VIDEO.to_owned())
    }
}

pub(crate) const NO_CAMERAS: &str = "cameras aren't available on this system";
pub(crate) const NO_VIDEO: &str = "video playback isn't available on this system";

static BACKEND: OnceLock<Arc<dyn MediaBackend>> = OnceLock::new();

/// Installs the backend of this system. The first call wins and later ones are ignored, so the
/// result says whether this one was installed.
pub fn set_media_backend(backend: Arc<dyn MediaBackend>) -> bool {
    BACKEND.set(backend).is_ok()
}

/// The backend that was installed, if any.
pub fn media_backend() -> Option<Arc<dyn MediaBackend>> {
    BACKEND.get().cloned()
}

/// The system's cameras, none without a backend.
pub fn camera_devices() -> Vec<CameraDevice> {
    media_backend()
        .map(|backend| backend.cameras())
        .unwrap_or_default()
}
