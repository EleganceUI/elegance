//! Video on macOS: an `AVPlayer` decodes, plays the sound and keeps it in time, and an `AVPlayerItemVideoOutput`
//! gives its pictures as NV12, which a dedicated thread owns exclusively and pushes to the player's feed.
//! All `AVPlayer` / `AVPlayerItem` calls are serialized onto that single worker thread via a command channel,
//! and end-of-playback is observed via `AVPlayerItemDidPlayToEndTimeNotification`.

use super::{CACurrentMediaTime, CMTime, CVBuffer, CVPixelBufferRelease, frame_of, nv12_settings};
use crate::media::video_worker::{VideoCommand, VideoShared, VideoWorker, drain_commands};
use block2::RcBlock;
use elg_core::log_warning;
use elg_media::{EngineHost, VideoEngine};
use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol, NSString};
use std::ptr::NonNull;
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// How often the thread looks for a picture while the video plays: often enough for a display of 240 Hz.
const PLAYING_WAIT: Duration = Duration::from_millis(4);
/// How often it looks while the video is paused, when a picture comes only after a seek.
const PAUSED_WAIT: Duration = Duration::from_millis(30);
/// `AVPlayerItemStatusReadyToPlay` and `AVPlayerItemStatusFailed`.
const READY: isize = 1;
const FAILED: isize = 2;

/// The AVFoundation objects owned exclusively by the single worker thread (never shared concurrently).
struct Objects {
    player: Retained<AnyObject>,
    item: Retained<AnyObject>,
    output: Retained<AnyObject>,
    end_observer: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

// SAFETY: `Objects` is transferred once to the dedicated worker thread (or created there) and
// never accessed concurrently (`Sync` is intentionally NOT implemented).
unsafe impl Send for Objects {}

impl Drop for Objects {
    fn drop(&mut self) {
        if let Some(observer) = self.end_observer.take() {
            let center = NSNotificationCenter::defaultCenter();
            // SAFETY: `observer` was returned by `addObserverForName_object_queue_usingBlock`.
            unsafe { center.removeObserver(observer.as_ref()) };
        }
    }
}

/// A video as AVFoundation plays it.
#[derive(Debug)]
pub struct AvVideo(VideoWorker);

/// The NSURL of a full path or of a URL with a scheme.
fn url_of(source: &str) -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"NSURL")?;
    let text = NSString::from_str(source);

    // SAFETY: class methods of NSURL that take a string.
    unsafe {
        if source.contains("://") {
            msg_send![class, URLWithString: &*text]
        } else {
            msg_send![class, fileURLWithPath: &*text]
        }
    }
}

/// The player of `url`, its item and the output of its pictures, the output added to the item.
fn objects_for(url: &AnyObject, shared: &Arc<VideoShared>) -> Option<Objects> {
    let item_class = AnyClass::get(c"AVPlayerItem")?;
    let player_class = AnyClass::get(c"AVPlayer")?;
    let output_class = AnyClass::get(c"AVPlayerItemVideoOutput")?;
    let settings = nv12_settings();

    // SAFETY: the class methods and initializers of AVFoundation, with the arguments they take.
    unsafe {
        let item: Option<Retained<AnyObject>> = msg_send![item_class, playerItemWithURL: url];
        let item = item?;
        let output: Allocated<AnyObject> = msg_send![output_class, alloc];
        let output: Option<Retained<AnyObject>> =
            msg_send![output, initWithPixelBufferAttributes: &*settings];
        let output = output?;

        let _: () = msg_send![&item, addOutput: &*output];

        let player: Option<Retained<AnyObject>> =
            msg_send![player_class, playerWithPlayerItem: &*item];
        let player = player?;

        let center = NSNotificationCenter::defaultCenter();
        let name = NSString::from_str("AVPlayerItemDidPlayToEndTimeNotification");
        let flag = Arc::downgrade(shared);
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(shared) = flag.upgrade() {
                shared.set_notified_end(true);
            }
        });
        let end_observer = center.addObserverForName_object_queue_usingBlock(
            Some(&name),
            Some(&item),
            None,
            &block,
        );

        Some(Objects {
            player,
            item,
            output,
            end_observer: Some(end_observer),
        })
    }
}

impl AvVideo {
    /// Opens `url`, which is a full path or a URL, paused. What goes wrong afterwards is told to `host`.
    pub fn open(url: &str, host: EngineHost) -> Result<Self, String> {
        let shared = Arc::new(VideoShared::new(f64::NAN));
        let objects = autoreleasepool(|_| {
            let address = url_of(url)?;

            objects_for(&address, &shared)
        })
        .ok_or_else(|| {
            format!("can't play {url}: not a valid file path or URL, or AVFoundation is missing")
        })?;
        let url_owned = url.to_owned();
        let worker_shared = shared.clone();
        let worker = VideoWorker::spawn("AvVideo", url, shared, false, move |commands| {
            Watcher {
                objects,
                shared: worker_shared,
                host,
                url: url_owned,
                ready: false,
                playing: false,
                looping: false,
                wants_picture: true,
            }
            .run(commands);
        })?;

        Ok(Self(worker))
    }
}

impl VideoEngine for AvVideo {
    fn play(&mut self) {
        self.0.play();
    }

    fn pause(&mut self) {
        self.0.pause();
    }

    fn seek(&mut self, seconds: f64) {
        self.0.seek(seconds);
    }

    fn set_volume(&mut self, volume: f32) {
        self.0.set_volume(volume);
    }

    fn set_muted(&mut self, muted: bool) {
        self.0.set_muted(muted);
    }

    fn set_looping(&mut self, looping: bool) {
        self.0.set_looping(looping);
    }

    fn position(&self) -> Option<f64> {
        self.0.position()
    }
}

/// Owns the `AVPlayer` exclusively on one thread, handles commands, takes pictures, and reports state.
struct Watcher {
    objects: Objects,
    shared: Arc<VideoShared>,
    host: EngineHost,
    url: String,
    ready: bool,
    playing: bool,
    looping: bool,
    wants_picture: bool,
}

impl Watcher {
    fn current_time(&self) -> Option<f64> {
        // SAFETY: a property of AVPlayer, called exclusively on this thread.
        let time: CMTime = unsafe { msg_send![&self.objects.player, currentTime] };

        time.seconds()
    }

    fn seek_to(&mut self, seconds: f64) {
        let time = CMTime::from_seconds(seconds);

        // SAFETY: a method of AVPlayer, called exclusively on this thread.
        unsafe {
            let _: () = msg_send![
                &self.objects.player,
                seekToTime: time,
                toleranceBefore: CMTime::ZERO,
                toleranceAfter: CMTime::ZERO
            ];
        }

        self.wants_picture = true;
        self.shared.set_position(seconds);
    }

    fn set_rate(&self, playing: bool) {
        // SAFETY: methods of AVPlayer, called exclusively on this thread.
        unsafe {
            if playing {
                let _: () = msg_send![&self.objects.player, play];
            } else {
                let _: () = msg_send![&self.objects.player, pause];
            }
        }
    }

    /// Handles a single command; returns `false` when the thread should stop.
    fn handle(&mut self, command: VideoCommand) -> bool {
        match command {
            VideoCommand::Play => {
                if self.shared.swap_ended(false) {
                    self.seek_to(0.0);
                }
                self.shared.set_notified_end(false);
                self.playing = true;
                self.set_rate(true);
            }
            VideoCommand::Pause => {
                self.playing = false;
                self.set_rate(false);
            }
            VideoCommand::Seek(seconds) => {
                self.shared.set_ended(false);
                self.shared.set_notified_end(false);
                self.seek_to(seconds);
            }
            VideoCommand::Volume(volume) => {
                // SAFETY: a property of AVPlayer, called exclusively on this thread.
                unsafe {
                    let _: () = msg_send![&self.objects.player, setVolume: volume];
                }
            }
            VideoCommand::Muted(muted) => {
                // SAFETY: a property of AVPlayer, called exclusively on this thread.
                unsafe {
                    let _: () = msg_send![&self.objects.player, setMuted: Bool::new(muted)];
                }
            }
            VideoCommand::Looping(looping) => {
                self.looping = looping;
            }
            VideoCommand::Stop => {
                self.playing = false;
                self.set_rate(false);
                return false;
            }
        }

        true
    }

    fn run(mut self, commands: mpsc::Receiver<VideoCommand>) {
        loop {
            let wait = if self.playing {
                PLAYING_WAIT
            } else {
                PAUSED_WAIT
            };

            if !drain_commands(&commands, wait, |command| self.handle(command)) {
                self.playing = false;
                self.set_rate(false);

                return;
            }

            let failed = autoreleasepool(|_| {
                let failed = self.look_at_the_item();

                if !failed {
                    if let Some(at) = self.current_time() {
                        self.shared.set_position(at);
                    }
                    self.take_picture();
                    self.handle_end();
                }

                failed
            });

            if failed {
                return;
            }
        }
    }

    /// Tells the host when the item is ready, with its length, or that it failed; true when it failed.
    fn look_at_the_item(&mut self) -> bool {
        if self.ready {
            return false;
        }

        let item = &self.objects.item;
        // SAFETY: a property of AVPlayerItem.
        let status: isize = unsafe { msg_send![item, status] };

        match status {
            READY => {
                // SAFETY: as above.
                let duration: CMTime = unsafe { msg_send![item, duration] };
                let seconds = duration.seconds().unwrap_or(0.0).max(0.0);

                self.ready = true;
                self.shared.set_duration(seconds);
                self.host.set_duration(seconds);
                self.host.set_ready();

                false
            }
            FAILED => {
                // SAFETY: the error of a failed item, and its description, properties of NSError.
                let reason = unsafe {
                    let error: Option<Retained<AnyObject>> = msg_send![item, error];
                    let description: Option<Retained<NSString>> =
                        error.and_then(|error| msg_send![&error, localizedDescription]);

                    description.map(|description| description.to_string())
                };
                let message = format!(
                    "can't play {}: {}",
                    self.url,
                    reason.unwrap_or_else(|| "AVFoundation could not open it".to_owned())
                );

                log_warning(&format!("video: {message}"));
                self.host.set_error(message);
                self.host.set_playing(false);

                true
            }
            _ => false,
        }
    }

    /// Pushes the picture that is due now, if the output has a new one, or the one at the player's time when one is
    /// wanted while it is paused.
    fn take_picture(&mut self) {
        let output = &self.objects.output;
        // SAFETY: methods of AVPlayerItemVideoOutput, which gives a pixel buffer that this owns (`copy`) and
        // releases.
        unsafe {
            let time: CMTime = msg_send![output, itemTimeForHostTime: CACurrentMediaTime()];
            let due: Bool = msg_send![output, hasNewPixelBufferForItemTime: time];
            let wanted = self.ready && self.wants_picture;

            if !due.as_bool() && !wanted {
                return;
            }

            let at = if due.as_bool() {
                time
            } else {
                msg_send![&self.objects.player, currentTime]
            };
            let buffer: *mut CVBuffer = msg_send![output, copyPixelBufferForItemTime: at, itemTimeForDisplay: std::ptr::null_mut::<CMTime>()];

            if buffer.is_null() {
                return;
            }

            if let Some(frame) = frame_of(buffer) {
                self.host.frames().push_data(frame);
                self.wants_picture = false;
            }

            CVPixelBufferRelease(buffer);
        }
    }

    /// Reacts to `AVPlayerItemDidPlayToEndTimeNotification`: restarts when looping, or marks ended.
    fn handle_end(&mut self) {
        if !self.shared.swap_notified_end(false) {
            return;
        }

        if !self.playing {
            return;
        }

        if self.looping {
            self.seek_to(0.0);
            self.set_rate(true);
        } else {
            self.playing = false;
            self.shared.set_ended(true);
            self.host.set_playing(false);
        }
    }
}
