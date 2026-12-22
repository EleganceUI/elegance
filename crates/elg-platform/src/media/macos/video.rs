//! Video on macOS: an `AVPlayer` decodes, plays the sound and keeps it in time, and an `AVPlayerItemVideoOutput`
//! gives its pictures as NV12, which a dedicated thread owns exclusively and pushes to the player's feed.
//! All `AVPlayer` / `AVPlayerItem` calls are serialized onto that single worker thread via a command channel,
//! and end-of-playback is observed via `AVPlayerItemDidPlayToEndTimeNotification`.

use super::{CACurrentMediaTime, CMTime, CVBuffer, CVPixelBufferRelease, frame_of, nv12_settings};
use block2::RcBlock;
use elg_core::log_warning;
use elg_media::{EngineHost, VideoEngine};
use objc2::msg_send;
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol, NSString};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// How often the thread looks for a picture while the video plays: often enough for a display of 240 Hz.
const PLAYING_WAIT: Duration = Duration::from_millis(4);
/// How often it looks while the video is paused, when a picture comes only after a seek.
const PAUSED_WAIT: Duration = Duration::from_millis(30);
/// `AVPlayerItemStatusReadyToPlay` and `AVPlayerItemStatusFailed`.
const READY: isize = 1;
const FAILED: isize = 2;

/// Commands sent from `AvVideo` to the single worker thread that owns `AVPlayer` and `AVPlayerItem`.
enum Command {
    Play,
    Pause,
    Seek(f64),
    Volume(f32),
    Muted(bool),
    Looping(bool),
    Stop,
}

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

/// Atomic state shared between `AvVideo` and its dedicated worker thread.
struct Shared {
    ended: AtomicBool,
    /// Set by the `AVPlayerItemDidPlayToEndTimeNotification` observer.
    notified_end: AtomicBool,
    /// The length in seconds, as the bits of an f64, 0 until it is known.
    duration: AtomicU64,
    /// The latest playback position in seconds, as the bits of an f64 (`f64::NAN` when unknown).
    position: AtomicU64,
}

impl Shared {
    fn duration(&self) -> f64 {
        f64::from_bits(self.duration.load(Ordering::Acquire))
    }

    fn position(&self) -> Option<f64> {
        let value = f64::from_bits(self.position.load(Ordering::Acquire));

        value.is_finite().then_some(value)
    }
}

/// A video as AVFoundation plays it.
pub struct AvVideo {
    url: String,
    shared: Arc<Shared>,
    commands: Sender<Command>,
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
fn objects_for(url: &AnyObject, shared: &Arc<Shared>) -> Option<Objects> {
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
                shared.notified_end.store(true, Ordering::Release);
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
        let shared = Arc::new(Shared {
            ended: AtomicBool::new(false),
            notified_end: AtomicBool::new(false),
            duration: AtomicU64::new(0),
            position: AtomicU64::new(f64::NAN.to_bits()),
        });
        let objects = autoreleasepool(|_| {
            let address = url_of(url)?;

            objects_for(&address, &shared)
        })
        .ok_or_else(|| {
            format!("can't play {url}: not a valid file path or URL, or AVFoundation is missing")
        })?;
        let (commands, receiver) = mpsc::channel();
        let watcher = Watcher {
            objects,
            shared: shared.clone(),
            host,
            url: url.to_owned(),
            commands: receiver,
            ready: false,
            playing: false,
            looping: false,
            wants_picture: true,
        };
        let thread = std::thread::Builder::new()
            .name("Elegance video".to_owned())
            .spawn(move || watcher.run())
            .map_err(|error| format!("can't play {url}: {error}"))?;

        Ok(Self {
            url: url.to_owned(),
            shared,
            commands,
            thread: Some(thread),
        })
    }
}

impl Drop for AvVideo {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);

        // The thread pauses, removes its notification observer, and pushes no picture after it ends.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl VideoEngine for AvVideo {
    fn play(&mut self) {
        let _ = self.commands.send(Command::Play);
    }

    fn pause(&mut self) {
        let _ = self.commands.send(Command::Pause);
    }

    fn seek(&mut self, seconds: f64) {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };

        let _ = self.commands.send(Command::Seek(seconds));
    }

    fn set_volume(&mut self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };

        let _ = self.commands.send(Command::Volume(volume));
    }

    fn set_muted(&mut self, muted: bool) {
        let _ = self.commands.send(Command::Muted(muted));
    }

    fn set_looping(&mut self, looping: bool) {
        let _ = self.commands.send(Command::Looping(looping));
    }

    fn position(&self) -> Option<f64> {
        if self.shared.ended.load(Ordering::Acquire) {
            return Some(self.shared.duration());
        }

        self.shared.position()
    }
}

impl std::fmt::Debug for AvVideo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AvVideo").field("url", &self.url).finish()
    }
}

/// Owns the `AVPlayer` exclusively on one thread, handles commands, takes pictures, and reports state.
struct Watcher {
    objects: Objects,
    shared: Arc<Shared>,
    host: EngineHost,
    url: String,
    commands: mpsc::Receiver<Command>,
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
        self.shared
            .position
            .store(seconds.to_bits(), Ordering::Release);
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
    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::Play => {
                if self.shared.ended.swap(false, Ordering::AcqRel) {
                    self.seek_to(0.0);
                }
                self.shared.notified_end.store(false, Ordering::Release);
                self.playing = true;
                self.set_rate(true);
            }
            Command::Pause => {
                self.playing = false;
                self.set_rate(false);
            }
            Command::Seek(seconds) => {
                self.shared.ended.store(false, Ordering::Release);
                self.shared.notified_end.store(false, Ordering::Release);
                self.seek_to(seconds);
            }
            Command::Volume(volume) => {
                // SAFETY: a property of AVPlayer, called exclusively on this thread.
                unsafe {
                    let _: () = msg_send![&self.objects.player, setVolume: volume];
                }
            }
            Command::Muted(muted) => {
                // SAFETY: a property of AVPlayer, called exclusively on this thread.
                unsafe {
                    let _: () = msg_send![&self.objects.player, setMuted: Bool::new(muted)];
                }
            }
            Command::Looping(looping) => {
                self.looping = looping;
            }
            Command::Stop => {
                self.playing = false;
                self.set_rate(false);
                return false;
            }
        }

        true
    }

    fn run(mut self) {
        loop {
            let wait = if self.playing {
                PLAYING_WAIT
            } else {
                PAUSED_WAIT
            };

            match self.commands.recv_timeout(wait) {
                Ok(command) => {
                    if !self.handle(command) {
                        return;
                    }
                    while let Ok(command) = self.commands.try_recv() {
                        if !self.handle(command) {
                            return;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.set_rate(false);
                    return;
                }
            }

            let failed = autoreleasepool(|_| {
                let failed = self.look_at_the_item();

                if !failed {
                    if let Some(at) = self.current_time() {
                        self.shared.position.store(at.to_bits(), Ordering::Release);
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
        if !self.shared.notified_end.swap(false, Ordering::AcqRel) {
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
            self.shared.ended.store(true, Ordering::Release);
            self.host.set_playing(false);
        }
    }
}
