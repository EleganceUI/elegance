//! Video on macOS: an `AVPlayer` decodes, plays the sound and keeps it in time, and an `AVPlayerItemVideoOutput`
//! gives its pictures as NV12, which a thread of the engine takes as they are due and pushes to the player's feed.
//! The same thread watches what the player says: when the item is ready (its length), when it failed, and when it
//! played to its end.

use super::{CACurrentMediaTime, CMTime, CVBuffer, CVPixelBufferRelease, frame_of, nv12_settings};
use elg_core::log_warning;
use elg_media::{EngineHost, VideoEngine};
use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::NSString;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

/// How often the thread looks for a picture while the video plays: often enough for a display of 240 Hz.
const PLAYING_WAIT: Duration = Duration::from_millis(4);
/// How often it looks while the video is paused, when a picture comes only after a seek.
const PAUSED_WAIT: Duration = Duration::from_millis(30);
/// `AVPlayerItemStatusReadyToPlay` and `AVPlayerItemStatusFailed`.
const READY: isize = 1;
const FAILED: isize = 2;
/// How close to its end a player that stopped by itself is taken to have played to it, in seconds.
const END_SLACK: f64 = 0.1;

/// The objects of AVFoundation that the engine and its thread share.
struct Objects {
    player: Retained<AnyObject>,
    item: Retained<AnyObject>,
    output: Retained<AnyObject>,
}

// SAFETY: AVPlayer, its item and the video output are used from more than one thread as AVFoundation allows: the
// output is made to be asked for pictures on a thread of the display, and the player is told to play, pause and seek
// and read from any thread.
unsafe impl Send for Objects {}
// SAFETY: as above.
unsafe impl Sync for Objects {}

/// What the engine and its thread share.
struct Shared {
    objects: Objects,
    looping: AtomicBool,
    /// It was asked to play, and has not been paused or played to its end since.
    playing: AtomicBool,
    /// It played to its end and was not asked to start over.
    ended: AtomicBool,
    /// A picture is wanted though the player has not said that a new one is due: the first, and after a seek.
    wants_picture: AtomicBool,
    stop: AtomicBool,
    /// The length in seconds, as the bits of an f64, 0 until it is known.
    duration: AtomicU64,
}

impl Shared {
    fn duration(&self) -> f64 {
        f64::from_bits(self.duration.load(Ordering::Acquire))
    }

    fn current_time(&self) -> Option<f64> {
        // SAFETY: a property of AVPlayer.
        let time: CMTime = unsafe { msg_send![&self.objects.player, currentTime] };

        time.seconds()
    }

    fn seek(&self, seconds: f64) {
        let time = CMTime::from_seconds(seconds);

        // SAFETY: a method of AVPlayer; the tolerances of zero make the seek exact.
        unsafe {
            let _: () = msg_send![
                &self.objects.player,
                seekToTime: time,
                toleranceBefore: CMTime::ZERO,
                toleranceAfter: CMTime::ZERO
            ];
        }

        self.wants_picture.store(true, Ordering::Release);
    }

    fn set_rate(&self, playing: bool) {
        // SAFETY: methods of AVPlayer.
        unsafe {
            if playing {
                let _: () = msg_send![&self.objects.player, play];
            } else {
                let _: () = msg_send![&self.objects.player, pause];
            }
        }
    }
}

/// A video as AVFoundation plays it.
pub struct AvVideo {
    url: String,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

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
fn objects_for(url: &AnyObject) -> Option<Objects> {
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

        Some(Objects {
            player: player?,
            item,
            output,
        })
    }
}

impl AvVideo {
    /// Opens `url`, which is a full path or a URL, paused. What goes wrong afterwards is told to `host`.
    pub fn open(url: &str, host: EngineHost) -> Result<Self, String> {
        let objects = autoreleasepool(|_| {
            let address = url_of(url)?;

            objects_for(&address)
        })
        .ok_or_else(|| {
            format!("can't play {url}: not a valid file path or URL, or AVFoundation is missing")
        })?;
        let shared = Arc::new(Shared {
            objects,
            looping: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            wants_picture: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            duration: AtomicU64::new(0),
        });
        let watcher = Watcher {
            shared: shared.clone(),
            host,
            url: url.to_owned(),
            ready: false,
        };
        let thread = std::thread::Builder::new()
            .name("Elegance video".to_owned())
            .spawn(move || watcher.run())
            .map_err(|error| format!("can't play {url}: {error}"))?;

        Ok(Self {
            url: url.to_owned(),
            shared,
            thread: Some(thread),
        })
    }
}

impl Drop for AvVideo {
    fn drop(&mut self) {
        self.shared.set_rate(false);
        self.shared.stop.store(true, Ordering::Release);

        // The thread pushes no picture after it ends.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl VideoEngine for AvVideo {
    fn play(&mut self) {
        if self.shared.ended.swap(false, Ordering::AcqRel) {
            self.shared.seek(0.0);
        }

        self.shared.playing.store(true, Ordering::Release);
        self.shared.set_rate(true);
    }

    fn pause(&mut self) {
        self.shared.playing.store(false, Ordering::Release);
        self.shared.set_rate(false);
    }

    fn seek(&mut self, seconds: f64) {
        self.shared.ended.store(false, Ordering::Release);

        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };

        self.shared.seek(seconds);
    }

    fn set_volume(&mut self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };

        // SAFETY: a property of AVPlayer.
        unsafe {
            let _: () = msg_send![&self.shared.objects.player, setVolume: volume];
        }
    }

    fn set_muted(&mut self, muted: bool) {
        // SAFETY: a property of AVPlayer.
        unsafe {
            let _: () = msg_send![&self.shared.objects.player, setMuted: Bool::new(muted)];
        }
    }

    fn set_looping(&mut self, looping: bool) {
        self.shared.looping.store(looping, Ordering::Release);
    }

    fn position(&self) -> Option<f64> {
        if self.shared.ended.load(Ordering::Acquire) {
            return Some(self.shared.duration());
        }

        autoreleasepool(|_| self.shared.current_time())
    }
}

impl std::fmt::Debug for AvVideo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AvVideo").field("url", &self.url).finish()
    }
}

/// Watches the player on a thread of its own, takes its pictures and tells the host what it says.
struct Watcher {
    shared: Arc<Shared>,
    host: EngineHost,
    url: String,
    ready: bool,
}

impl Watcher {
    fn run(mut self) {
        while !self.shared.stop.load(Ordering::Acquire) {
            let failed = autoreleasepool(|_| {
                let failed = self.look_at_the_item();

                if !failed {
                    self.take_picture();
                    self.look_for_the_end();
                }

                failed
            });

            if failed {
                return;
            }

            let wait = if self.shared.playing.load(Ordering::Acquire) {
                PLAYING_WAIT
            } else {
                PAUSED_WAIT
            };

            std::thread::sleep(wait);
        }
    }

    /// Tells the host when the item is ready, with its length, or that it failed; true when it failed.
    fn look_at_the_item(&mut self) -> bool {
        if self.ready {
            return false;
        }

        let item = &self.shared.objects.item;
        // SAFETY: a property of AVPlayerItem.
        let status: isize = unsafe { msg_send![item, status] };

        match status {
            READY => {
                // SAFETY: as above.
                let duration: CMTime = unsafe { msg_send![item, duration] };
                let seconds = duration.seconds().unwrap_or(0.0).max(0.0);

                self.ready = true;
                self.shared
                    .duration
                    .store(seconds.to_bits(), Ordering::Release);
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
    fn take_picture(&self) {
        let output = &self.shared.objects.output;
        // SAFETY: methods of AVPlayerItemVideoOutput, which gives a pixel buffer that this owns (`copy`) and
        // releases.
        unsafe {
            let time: CMTime = msg_send![output, itemTimeForHostTime: CACurrentMediaTime()];
            let due: Bool = msg_send![output, hasNewPixelBufferForItemTime: time];
            let wanted = self.ready && self.shared.wants_picture.load(Ordering::Acquire);

            if !due.as_bool() && !wanted {
                return;
            }

            let at = if due.as_bool() {
                time
            } else {
                msg_send![&self.shared.objects.player, currentTime]
            };
            let buffer: *mut CVBuffer = msg_send![output, copyPixelBufferForItemTime: at, itemTimeForDisplay: std::ptr::null_mut::<CMTime>()];

            if buffer.is_null() {
                return;
            }

            if let Some(frame) = frame_of(buffer) {
                self.host.frames().push_data(frame);
                self.shared.wants_picture.store(false, Ordering::Release);
            }

            CVPixelBufferRelease(buffer);
        }
    }

    /// A player that was playing and stopped by itself at the end played to it: it starts over when it loops, and
    /// says that it stopped when it does not.
    fn look_for_the_end(&self) {
        let shared = &self.shared;

        if !self.ready || !shared.playing.load(Ordering::Acquire) {
            return;
        }

        // SAFETY: a property of AVPlayer.
        let rate: f32 = unsafe { msg_send![&shared.objects.player, rate] };
        let at = shared.current_time().unwrap_or(0.0);

        if rate != 0.0 || at < shared.duration() - END_SLACK {
            return;
        }

        if shared.looping.load(Ordering::Acquire) {
            shared.seek(0.0);
            shared.set_rate(true);
        } else {
            shared.playing.store(false, Ordering::Release);
            shared.ended.store(true, Ordering::Release);
            self.host.set_playing(false);
        }
    }
}
