//! Playing sound: short effects, music from a file, and the output they go to.

use crate::decode::{Opened, Resampler, convert, decode_bytes, remix};
use crate::mixer::{BufferSource, Mixer, SharedMixer, Source};
use crate::remote::{Remote, RemoteSetter};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use elg_core::{Error, log_error, log_warning};
use elg_reactive::Binding;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::Duration;

/// The output that sounds go to, which is the default one of the system, started the first time
/// something plays.
pub(crate) struct Engine {
    pub mixer: SharedMixer,
    pub rate: u32,
    /// 1 or 2: a device with more channels is given the sound on the first two.
    pub channels: u16,
}

static ENGINE: OnceLock<Option<Engine>> = OnceLock::new();

/// The engine, or `None` where there is no output.
pub(crate) fn engine() -> Option<&'static Engine> {
    ENGINE.get_or_init(start_engine).as_ref()
}

/// Starts the output on a thread of its own, which keeps the stream: a stream cannot move between
/// threads.
fn start_engine() -> Option<Engine> {
    let (told, heard) = std::sync::mpsc::channel();

    std::thread::Builder::new()
        .name("Elegance audio".to_owned())
        .spawn(move || {
            let mixer: SharedMixer = Arc::new(Mutex::new(Mixer::default()));

            match open_output(mixer.clone()) {
                Some((stream, rate, channels)) => {
                    let _ = told.send(Some(Engine {
                        mixer,
                        rate,
                        channels,
                    }));

                    // The stream plays for as long as the thread has it.
                    loop {
                        std::thread::park();
                        let _ = &stream;
                    }
                }
                None => {
                    log_warning("audio: no output device; sounds won't play");

                    let _ = told.send(None);
                }
            }
        })
        .ok()?;

    heard.recv().ok().flatten()
}

fn open_output(mixer: SharedMixer) -> Option<(cpal::Stream, u32, u16)> {
    let device = crate::devices::default_host().default_output_device()?;
    let supported = device
        .supported_output_configs()
        .ok()?
        .find(|config| config.sample_format() == cpal::SampleFormat::F32)?;
    let wanted = device.default_output_config().ok()?;
    let config = supported
        .try_with_sample_rate(wanted.sample_rate())
        .unwrap_or_else(|| supported.with_max_sample_rate());
    let device_channels = usize::from(config.channels()).max(1);
    let rate = config.sample_rate().0;
    let engine_channels = device_channels.clamp(1, 2);
    let mut block: Vec<f32> = Vec::with_capacity(4096 * engine_channels);
    let stream = device
        .build_output_stream(
            &config.config(),
            move |data: &mut [f32], _| {
                let frames = data.len() / device_channels.max(1);

                block.resize(frames * engine_channels, 0.0);

                if let Ok(mut mixer) = mixer.try_lock() {
                    mixer.render(&mut block, engine_channels);
                } else {
                    block.fill(0.0);
                }

                // The sound is on the first two channels of the device.
                data.fill(0.0);

                for (out, frame) in data
                    .chunks_exact_mut(device_channels.max(1))
                    .zip(block.chunks_exact(engine_channels))
                {
                    out[..engine_channels].copy_from_slice(frame);
                }
            },
            |error| log_error(&format!("audio output: {error}")),
            None,
        )
        .ok()?;

    stream.play().ok()?;

    Some((stream, rate, engine_channels as u16))
}

/// How a sound is played.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayOptions {
    /// 1 is the sound as it is; more is louder, and less than 0 is silence.
    pub volume: f32,
    /// How fast it plays, and so how high: 1 is as it is, at least 0.01.
    pub pitch: f32,
    /// -1 is the left side only and 1 the right, 0 both alike.
    pub pan: f32,
}

impl Default for PlayOptions {
    fn default() -> Self {
        Self {
            volume: 1.0,
            pitch: 1.0,
            pan: 0.0,
        }
    }
}

struct SoundData {
    samples: Vec<f32>,
    rate: u32,
    channels: u16,
    /// The samples at the rate and channels of the output, made the first time they are played.
    converted: Mutex<Option<Arc<[f32]>>>,
}

/// A short sound, held in memory whole: an effect. Copies share the sound.
#[derive(Clone)]
pub struct Sound {
    data: Arc<SoundData>,
}

impl Sound {
    /// Decodes a WAV, FLAC or MP3 file. A `Resource` error says why not.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)
            .map_err(|error| Error::resource(format!("can't read {}: {error}", path.display())))?;
        let extension = path.extension().and_then(|e| e.to_str());

        Self::decode(bytes, extension, &path.display().to_string())
    }

    /// Decodes a WAV, FLAC or MP3 file that is in memory.
    pub fn load_data(bytes: &[u8]) -> Result<Self, Error> {
        Self::decode(bytes.to_vec(), None, "the data")
    }

    fn decode(bytes: Vec<u8>, extension: Option<&str>, name: &str) -> Result<Self, Error> {
        let decoded = decode_bytes(bytes, extension).map_err(|why| {
            Error::resource(format!(
                "{name} isn't audio this build can decode (WAV, FLAC, MP3): {why}"
            ))
        })?;

        Ok(Self {
            data: Arc::new(SoundData {
                samples: decoded.samples,
                rate: decoded.rate,
                channels: decoded.channels,
                converted: Mutex::new(None),
            }),
        })
    }

    /// How long it is, in seconds.
    pub fn duration(&self) -> f64 {
        let frames = self.data.samples.len() / usize::from(self.data.channels.max(1));

        frames as f64 / f64::from(self.data.rate.max(1))
    }

    /// Starts the sound at its own volume and pitch, in the middle. See [`play_with`](Self::play_with).
    pub fn play(&self) {
        self.play_with(PlayOptions::default());
    }

    /// Starts the sound, which goes on while this returns. Every call is a sound of its own: they
    /// play together. Nothing happens where there is no output.
    pub fn play_with(&self, options: PlayOptions) {
        let Some(engine) = engine() else {
            return;
        };
        let data = {
            let mut converted = self
                .data
                .converted
                .lock()
                .unwrap_or_else(|e| e.into_inner());

            converted
                .get_or_insert_with(|| {
                    convert(
                        &self.data.samples,
                        self.data.rate,
                        self.data.channels,
                        engine.rate,
                        engine.channels,
                    )
                    .into()
                })
                .clone()
        };
        let source = BufferSource {
            data,
            channels: usize::from(engine.channels),
            position: 0.0,
            speed: f64::from(if options.pitch.is_finite() {
                options.pitch.max(0.01)
            } else {
                1.0
            }),
            volume: if options.volume.is_finite() {
                options.volume.max(0.0)
            } else {
                0.0
            },
            pan: if options.pan.is_finite() {
                options.pan.clamp(-1.0, 1.0)
            } else {
                0.0
            },
        };

        if let Ok(mut mixer) = engine.mixer.lock() {
            mixer.add(Box::new(source));
        }
    }
}

/// What a player and the thread that decodes for it share.
struct PlayerCore {
    rate: u32,
    channels: usize,
    queue: Mutex<VecDeque<f32>>,
    wake: Condvar,
    playing: AtomicBool,
    looping: AtomicBool,
    volume: AtomicU32,
    /// `(base_seconds, played_frames)` updated together under a single lock so seeks never tear
    /// between `base` and `played`.
    clock: Mutex<(f64, u64)>,
    /// The file is over, and nothing more will come.
    finished: AtomicBool,
    seek: Mutex<Option<f64>>,
    closed: AtomicBool,
    duration: Mutex<f64>,
}

impl PlayerCore {
    fn time(&self) -> f64 {
        let (base, played_frames) = *self.clock.lock().unwrap_or_else(|e| e.into_inner());
        let played = played_frames as f64 / f64::from(self.rate.max(1));
        let duration = *self.duration.lock().unwrap_or_else(|e| e.into_inner());

        let time = base + played;

        // A loop wraps.
        if self.looping.load(Ordering::Relaxed) && duration > 0.0 {
            time % duration
        } else {
            time
        }
    }

    fn set_time(&self, seconds: f64) {
        *self.clock.lock().unwrap_or_else(|e| e.into_inner()) = (seconds, 0);
    }
}

/// The player's place in the mixer: it takes what the decoder queued.
struct PlayerSource {
    core: Weak<PlayerCore>,
    /// Frames played while `clock` was contended on the RT thread, flushed on the next turn.
    unflushed_frames: u64,
}

impl Source for PlayerSource {
    fn render(&mut self, out: &mut [f32], channels: usize) -> bool {
        let Some(core) = self.core.upgrade() else {
            return false;
        };

        if !core.playing.load(Ordering::Acquire) {
            return true;
        }

        let volume = f32::from_bits(core.volume.load(Ordering::Relaxed));
        let Ok(mut queue) = core.queue.try_lock() else {
            return true;
        };
        let mut frames = 0_u64;

        for frame in out.chunks_exact_mut(channels) {
            if queue.len() < channels {
                break;
            }

            for sample in frame.iter_mut() {
                *sample += queue.pop_front().unwrap_or(0.0) * volume;
            }

            frames += 1;
        }

        let empty = queue.is_empty();

        drop(queue);

        let total_frames = self.unflushed_frames + frames;
        if total_frames > 0 {
            if let Ok(mut clock) = core.clock.try_lock() {
                clock.1 += total_frames;
                self.unflushed_frames = 0;
            } else {
                self.unflushed_frames = total_frames;
            }
        }
        core.wake.notify_one();

        // Over: the file has been read to its end and what was read has been heard.
        if empty && core.finished.load(Ordering::Acquire) {
            core.playing.store(false, Ordering::Release);
        }

        true
    }
}

/// Decodes a file for a player, ahead of what is heard.
fn decode_for(core: Arc<PlayerCore>, mut opened: Opened) {
    let mut resampler = Resampler::new(opened.rate, core.rate, core.channels as u16);
    let ahead = core.rate as usize * core.channels;
    let mut decoded_since_seek = false;

    loop {
        if core.closed.load(Ordering::Acquire) {
            return;
        }

        let sought = core.seek.lock().unwrap_or_else(|e| e.into_inner()).take();

        if let Some(seconds) = sought {
            opened.seek(seconds);
            resampler.reset();
            decoded_since_seek = false;
            core.queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
            core.set_time(seconds);
            core.finished.store(false, Ordering::Release);
        }

        let wanted = {
            let queue = core.queue.lock().unwrap_or_else(|e| e.into_inner());

            !core.finished.load(Ordering::Acquire) && queue.len() < ahead
        };

        if !wanted {
            let guard = core.queue.lock().unwrap_or_else(|e| e.into_inner());
            let _ = core.wake.wait_timeout(guard, Duration::from_millis(20));

            continue;
        }

        match opened.next() {
            Some(packet) => {
                decoded_since_seek = true;
                let mixed = remix(&packet, opened.channels, core.channels as u16);
                let mut out = Vec::new();

                resampler.process(&mixed, &mut out);
                core.queue
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend(out);
            }
            None if core.looping.load(Ordering::Acquire)
                && decoded_since_seek
                && opened.seek(0.0) =>
            {
                decoded_since_seek = false;
                resampler.reset();
            }
            None => core.finished.store(true, Ordering::Release),
        }
    }
}

/// What the ticker publishes of a player to the UI thread.
struct Published {
    core: Arc<PlayerCore>,
    playing: RemoteSetter<bool>,
    time: RemoteSetter<f64>,
    last: Mutex<(bool, f64)>,
}

impl Published {
    fn publish(&self) {
        let now = (self.core.playing.load(Ordering::Acquire), self.core.time());
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());

        if last.0 != now.0 {
            self.playing.set(now.0);
        }

        if (last.1 - now.1).abs() > 1e-3 {
            self.time.set(now.1);
        }

        *last = now;
    }
}

/// The players that are heard, which one thread tells the UI thread about about fifteen times a
/// second while any plays.
struct Ticker {
    players: Mutex<Vec<Weak<Published>>>,
    wake: Condvar,
}

fn ticker() -> &'static Ticker {
    static TICKER: OnceLock<Ticker> = OnceLock::new();

    let ticker = TICKER.get_or_init(|| Ticker {
        players: Mutex::new(Vec::new()),
        wake: Condvar::new(),
    });

    static STARTED: OnceLock<()> = OnceLock::new();

    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("Elegance audio ticker".to_owned())
            .spawn(|| tick(ticker_ref()));
    });

    ticker
}

fn ticker_ref() -> &'static Ticker {
    ticker()
}

fn tick(ticker: &'static Ticker) {
    loop {
        let alive: Vec<Arc<Published>> = {
            let mut players = ticker.players.lock().unwrap_or_else(|e| e.into_inner());

            players.retain(|player| player.strong_count() > 0);

            players.iter().filter_map(Weak::upgrade).collect()
        };
        let any_playing = alive
            .iter()
            .any(|player| player.core.playing.load(Ordering::Acquire));

        // One more look after the last stops, so that what the UI thread has settles.
        for player in &alive {
            player.publish();
        }

        let guard = ticker.players.lock().unwrap_or_else(|e| e.into_inner());

        if any_playing {
            let _ = ticker.wake.wait_timeout(guard, Duration::from_millis(66));
        } else {
            let _ = ticker.wake.wait_timeout(guard, Duration::from_millis(500));
        }
    }
}

/// A piece of music that plays from a file as it is read. Copies of it control the same player.
#[derive(Clone)]
pub struct AudioPlayer {
    inner: std::rc::Rc<PlayerInner>,
}

struct PlayerInner {
    core: Option<Arc<PlayerCore>>,
    published: Option<Arc<Published>>,
    playing: Remote<bool>,
    time: Remote<f64>,
    duration: Remote<f64>,
    volume: Remote<f32>,
    looping: Remote<bool>,
}

impl Drop for PlayerInner {
    fn drop(&mut self) {
        if let Some(core) = &self.core {
            core.closed.store(true, Ordering::Release);
            core.playing.store(false, Ordering::Release);
            core.wake.notify_all();
        }
    }
}

impl AudioPlayer {
    /// Opens `path`, paused at the start. A `Resource` error says why not. Where there is no output
    /// the player is silent: it never plays.
    pub fn new(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let file = std::fs::File::open(path)
            .map_err(|error| Error::resource(format!("can't open {}: {error}", path.display())))?;
        let extension = path.extension().and_then(|e| e.to_str());
        let opened = Opened::open(Box::new(file), extension).map_err(|why| {
            Error::resource(format!(
                "{} isn't audio this build can play (WAV, FLAC, MP3): {why}",
                path.display()
            ))
        })?;

        Ok(Self::from_opened(opened))
    }

    fn from_opened(opened: Opened) -> Self {
        let playing = Remote::new(false);
        let time = Remote::new(0.0);
        let duration = Remote::new(0.0);
        let volume = Remote::new(1.0);
        let looping = Remote::new(false);

        let Some(engine) = engine() else {
            return Self {
                inner: std::rc::Rc::new(PlayerInner {
                    core: None,
                    published: None,
                    playing,
                    time,
                    duration,
                    volume,
                    looping,
                }),
            };
        };
        let total = opened.duration.unwrap_or(0.0);
        let core = Arc::new(PlayerCore {
            rate: engine.rate,
            channels: usize::from(engine.channels),
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            playing: AtomicBool::new(false),
            looping: AtomicBool::new(false),
            volume: AtomicU32::new(1.0_f32.to_bits()),
            clock: Mutex::new((0.0, 0)),
            finished: AtomicBool::new(false),
            seek: Mutex::new(None),
            closed: AtomicBool::new(false),
            duration: Mutex::new(total),
        });
        let published = Arc::new(Published {
            core: core.clone(),
            playing: playing.setter(),
            time: time.setter(),
            last: Mutex::new((false, 0.0)),
        });

        duration.set(total);

        if let Ok(mut mixer) = engine.mixer.lock() {
            mixer.add(Box::new(PlayerSource {
                core: Arc::downgrade(&core),
                unflushed_frames: 0,
            }));
        }

        let for_thread = core.clone();

        let _ = std::thread::Builder::new()
            .name("Elegance decoder".to_owned())
            .spawn(move || decode_for(for_thread, opened));

        ticker()
            .players
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::downgrade(&published));

        Self {
            inner: std::rc::Rc::new(PlayerInner {
                core: Some(core),
                published: Some(published),
                playing,
                time,
                duration,
                volume,
                looping,
            }),
        }
    }

    /// Plays, from the start if it had come to the end.
    pub fn play(&self) {
        let Some(core) = &self.inner.core else {
            return;
        };

        if core.finished.load(Ordering::Acquire)
            && core
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
        {
            self.seek(0.0);
        }

        core.playing.store(true, Ordering::Release);
        self.inner.playing.set(true);
        ticker().wake.notify_all();
    }

    pub fn pause(&self) {
        let Some(core) = &self.inner.core else {
            return;
        };

        core.playing.store(false, Ordering::Release);
        self.inner.playing.set(false);
        self.publish();
    }

    /// Plays if it is paused and pauses if it plays.
    pub fn toggle(&self) {
        if self
            .inner
            .core
            .as_ref()
            .is_some_and(|core| core.playing.load(Ordering::Acquire))
        {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Pauses and goes back to the start.
    pub fn stop(&self) {
        self.pause();
        self.seek(0.0);
    }

    /// Goes to `seconds` from the start, held to the length. The time shows it at once.
    pub fn seek(&self, seconds: f64) {
        let Some(core) = &self.inner.core else {
            return;
        };
        let duration = *core.duration.lock().unwrap_or_else(|e| e.into_inner());
        let seconds = if !seconds.is_finite() {
            if seconds.is_sign_positive() && seconds.is_infinite() {
                duration.max(0.0)
            } else {
                0.0
            }
        } else if duration > 0.0 {
            seconds.clamp(0.0, duration)
        } else {
            seconds.max(0.0)
        };

        *core.seek.lock().unwrap_or_else(|e| e.into_inner()) = Some(seconds);
        core.set_time(seconds);
        core.finished.store(false, Ordering::Release);
        core.queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
        core.wake.notify_all();
        self.inner.time.set(seconds);
    }

    /// 0 is silence, 1 is the file as it is; a volume that is less than 0 or not finite is 0.
    pub fn set_volume(&self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.max(0.0)
        } else {
            0.0
        };

        if let Some(core) = &self.inner.core {
            core.volume.store(volume.to_bits(), Ordering::Relaxed);
        }

        self.inner.volume.set(volume);
    }

    pub fn set_looping(&self, looping: bool) {
        if let Some(core) = &self.inner.core {
            core.looping.store(looping, Ordering::Release);
        }

        self.inner.looping.set(looping);
    }

    fn publish(&self) {
        if let Some(published) = &self.inner.published {
            published.publish();
        }
    }

    /// Whether it plays. A read that effects and computed values depend on, as the rest are.
    pub fn is_playing(&self) -> bool {
        self.inner.playing.get()
    }

    /// Where it is, in seconds from the start.
    pub fn time(&self) -> f64 {
        self.inner.time.get()
    }

    /// How long it is, in seconds, or 0 where that is not known.
    pub fn duration(&self) -> f64 {
        self.inner.duration.get()
    }

    pub fn volume(&self) -> f32 {
        self.inner.volume.get()
    }

    pub fn is_looping(&self) -> bool {
        self.inner.looping.get()
    }

    /// The position as a number of seconds that writing seeks to, for a slider.
    pub fn time_binding(&self) -> Binding<f32> {
        let (read, write) = (self.clone(), self.clone());

        Binding::new(
            move || read.time() as f32,
            move |seconds| write.seek(f64::from(seconds)),
        )
    }

    /// The volume as a number that writing sets, for a slider.
    pub fn volume_binding(&self) -> Binding<f32> {
        let (read, write) = (self.clone(), self.clone());

        Binding::new(
            move || read.volume(),
            move |volume| write.set_volume(volume),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav::encode_wav;

    fn wav(frames: usize, rate: u32) -> Vec<u8> {
        let samples: Vec<f32> = (0..frames)
            .map(|i| ((i % 100) as f32 / 100.0) - 0.5)
            .collect();

        encode_wav(&samples, rate, 1)
    }

    #[test]
    fn a_sound_decodes_from_memory_and_knows_how_long_it_is() {
        let sound = Sound::load_data(&wav(11025, 22050)).unwrap();

        assert!((sound.duration() - 0.5).abs() < 0.01);

        // Playing it, where there is no output or where there is, does nothing wrong.
        sound.play_with(PlayOptions {
            volume: 0.0,
            ..PlayOptions::default()
        });
    }

    #[test]
    fn what_cannot_be_read_or_is_not_audio_is_a_resource_error() {
        let missing = Sound::load("no-such-file.wav").err().expect("an error");

        assert!(missing.to_string().contains("can't read"), "{missing}");

        let garbage = Sound::load_data(&[7; 100]).err().expect("an error");

        assert!(
            garbage
                .to_string()
                .contains("isn't audio this build can decode"),
            "{garbage}"
        );
        assert!(AudioPlayer::new("no-such-file.mp3").err().is_some());
    }

    #[test]
    fn a_player_is_paused_at_the_start_and_keeps_its_volume_and_looping() {
        let dir = std::env::temp_dir().join(format!("elg-media-{}", std::process::id()));

        std::fs::create_dir_all(&dir).unwrap();

        let path = dir.join("tone.wav");

        std::fs::write(&path, wav(16000, 8000)).unwrap();

        let player = AudioPlayer::new(&path).unwrap();

        assert!(!player.is_playing());
        assert_eq!(player.time(), 0.0);
        assert_eq!(player.volume(), 1.0);

        player.set_volume(-3.0);
        assert_eq!(player.volume(), 0.0);
        player.set_volume(f32::NAN);
        assert_eq!(player.volume(), 0.0);
        player.set_volume(0.25);
        assert_eq!(player.volume(), 0.25);

        player.set_looping(true);
        assert!(player.is_looping());

        // Without an output the player is silent and never plays.
        if engine().is_none() {
            player.play();

            assert!(!player.is_playing());
            assert_eq!(player.duration(), 0.0);
        }

        std::fs::remove_dir_all(&dir).ok();
    }
}
