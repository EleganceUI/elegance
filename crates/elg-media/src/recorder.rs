//! Recording sound from a microphone.

use crate::decode::{Resampler, remix_into};
use crate::devices::input_device;
use crate::remote::{Remote, RemoteSetter};
use crate::wav::encode_wav;
use cpal::traits::{DeviceTrait, StreamTrait};
use elg_core::{Error, log_warning, ui_tasks::deliver_foreign_exception};
use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Default maximum kept sample count (~256 MiB of f32 samples).
const DEFAULT_MAX_SAMPLES: usize = 64 * 1024 * 1024;

/// Called with each block of samples that is recorded, on the audio thread, interleaved.
pub type SamplesFn = Box<dyn FnMut(&[f32]) + Send>;

/// How a recorder is made.
pub struct AudioRecorderOptions {
    /// The microphone to use, or none for the default.
    pub device_id: String,
    /// Frames a second, held to 8,000 to 192,000.
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// Called with each block that is recorded. A function that panics is not called again, and
    /// the panic is raised again on the UI thread.
    pub on_samples: Option<SamplesFn>,
    /// Whether the samples are kept, for `samples`, `wav` and `duration`. Without it they only go to
    /// `on_samples`, and memory does not grow.
    pub keeps_samples: bool,
    /// Maximum number of samples kept in memory when `keeps_samples` is true. `None` is unbounded.
    pub max_samples: Option<usize>,
}

impl Default for AudioRecorderOptions {
    fn default() -> Self {
        Self {
            device_id: String::new(),
            sample_rate: 48000,
            channels: 1,
            on_samples: None,
            keeps_samples: true,
            max_samples: Some(DEFAULT_MAX_SAMPLES),
        }
    }
}

struct Shared {
    rate: u32,
    channels: usize,
    keeps: bool,
    max_samples: Option<usize>,
    samples: Mutex<Vec<f32>>,
    /// The loudest sample since the last look, as the bits of an f32.
    peak: AtomicU32,
    on_samples: Mutex<Option<SamplesFn>>,
    failed: AtomicBool,
    recording: AtomicBool,
    /// Incremented on every `start` and `stop` so stale updates from an older session are ignored.
    generation: AtomicU64,
}

/// A microphone, recorded to memory. Making one does not open the microphone: `start` does.
#[derive(Clone)]
pub struct AudioRecorder {
    inner: std::rc::Rc<RecorderInner>,
}

struct RecorderInner {
    shared: Arc<Shared>,
    /// Tells the thread of the recording in progress, if any, to stop.
    stop: RefCell<Option<Sender<()>>>,
    /// Previous or active recorder thread, joined by the next session before opening the device.
    thread: RefCell<Option<JoinHandle<()>>>,
    device_id: String,
    recording: Remote<bool>,
    duration: Remote<f64>,
    level: Remote<f32>,
    error: Remote<String>,
}

impl Drop for RecorderInner {
    fn drop(&mut self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        self.shared.recording.store(false, Ordering::Release);

        if let Some(stop) = self.stop.get_mut().take() {
            let _ = stop.send(());
        }
    }
}

impl AudioRecorder {
    pub fn new(options: AudioRecorderOptions) -> Self {
        let shared = Arc::new(Shared {
            rate: options.sample_rate.clamp(8000, 192_000),
            channels: usize::from(options.channels.clamp(1, 2)),
            keeps: options.keeps_samples,
            max_samples: options.max_samples,
            samples: Mutex::new(Vec::new()),
            peak: AtomicU32::new(0),
            on_samples: Mutex::new(options.on_samples),
            failed: AtomicBool::new(false),
            recording: AtomicBool::new(false),
            generation: AtomicU64::new(0),
        });
        Self {
            inner: std::rc::Rc::new(RecorderInner {
                shared,
                stop: RefCell::new(None),
                thread: RefCell::new(None),
                device_id: options.device_id,
                recording: Remote::new(false),
                duration: Remote::new(0.0),
                level: Remote::new(0.0),
                error: Remote::new(String::new()),
            }),
        }
    }

    /// Opens the microphone and records, after what was recorded. A failure is in
    /// [`error`](Self::error).
    pub fn start(&self) {
        let inner = &self.inner;

        if inner.shared.recording.load(Ordering::Acquire) {
            return;
        }

        inner.error.set(String::new());

        let (stop, commands) = channel();
        let previous = inner.thread.borrow_mut().take();
        let shared = inner.shared.clone();
        let generation = shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let device_id = inner.device_id.clone();
        let setters = SessionSetters {
            recording: inner.recording.setter(),
            duration: inner.duration.setter(),
            level: inner.level.setter(),
            error: inner.error.setter(),
        };

        // The thread looks at this flag as it starts, so it is set before the thread is.
        shared.recording.store(true, Ordering::Release);

        let spawned = std::thread::Builder::new()
            .name("Elegance recorder".to_owned())
            .spawn(move || run_input(shared, generation, previous, device_id, commands, setters));

        match spawned {
            Ok(handle) => {
                *inner.stop.borrow_mut() = Some(stop);
                *inner.thread.borrow_mut() = Some(handle);
            }
            Err(_) => {
                inner.shared.recording.store(false, Ordering::Release);
                inner.error.set("can't start the microphone".to_owned());
            }
        }
    }

    /// Stops the microphone. What was recorded stays.
    pub fn stop(&self) {
        self.inner.shared.generation.fetch_add(1, Ordering::AcqRel);
        self.inner.shared.recording.store(false, Ordering::Release);

        if let Some(stop) = self.inner.stop.borrow_mut().take() {
            let _ = stop.send(());
        }

        self.inner.recording.set(false);
        self.inner.level.set(0.0);
        self.inner.duration.set(self.seconds());
    }

    pub fn toggle(&self) {
        if self.inner.shared.recording.load(Ordering::Acquire) {
            self.stop();
        } else {
            self.start();
        }
    }

    /// Drops what was recorded.
    pub fn clear(&self) {
        self.inner
            .shared
            .samples
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.inner.duration.set(0.0);
    }

    fn seconds(&self) -> f64 {
        let frames = self
            .inner
            .shared
            .samples
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
            / self.inner.shared.channels;

        frames as f64 / f64::from(self.inner.shared.rate)
    }

    pub fn is_recording(&self) -> bool {
        self.inner.recording.get()
    }

    /// How long the recording is, in seconds, updated about fifteen times a second while it goes on.
    pub fn duration(&self) -> f64 {
        self.inner.duration.get()
    }

    /// The loudest sample since the last update, 0 to 1, and 0 when it is stopped.
    pub fn level(&self) -> f32 {
        self.inner.level.get()
    }

    /// What is wrong, or an empty text.
    pub fn error(&self) -> String {
        self.inner.error.get()
    }

    pub fn sample_rate(&self) -> u32 {
        self.inner.shared.rate
    }

    pub fn channels(&self) -> u16 {
        self.inner.shared.channels as u16
    }

    /// A copy of what was recorded, interleaved, between -1 and 1.
    pub fn samples(&self) -> Vec<f32> {
        self.inner
            .shared
            .samples
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The recording as a WAV file of 16 bit PCM.
    pub fn wav(&self) -> Vec<u8> {
        let samples = self
            .inner
            .shared
            .samples
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        encode_wav(
            &samples,
            self.inner.shared.rate,
            self.inner.shared.channels as u16,
        )
    }

    /// Writes the recording as a WAV file, replacing what is there.
    pub fn save_wav(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        let path = path.as_ref();

        std::fs::write(path, self.wav())
            .map_err(|error| Error::resource(format!("can't write {}: {error}", path.display())))
    }

    /// The recording as a sound to play.
    pub fn sound(&self) -> Result<crate::Sound, Error> {
        crate::Sound::load_data(&self.wav())
    }
}

struct SessionSetters {
    recording: RemoteSetter<bool>,
    duration: RemoteSetter<f64>,
    level: RemoteSetter<f32>,
    error: RemoteSetter<String>,
}

fn is_current(shared: &Shared, generation: u64) -> bool {
    shared.recording.load(Ordering::Acquire)
        && shared.generation.load(Ordering::Acquire) == generation
}

/// Opens the microphone on this thread and records until told to stop.
fn run_input(
    shared: Arc<Shared>,
    generation: u64,
    previous: Option<JoinHandle<()>>,
    device_id: String,
    commands: std::sync::mpsc::Receiver<()>,
    setters: SessionSetters,
) {
    // Wait for any previous recording session to release the device before opening a new one.
    if let Some(handle) = previous {
        let _ = handle.join();
    }

    if !is_current(&shared, generation) {
        return;
    }

    let fail = |message: &str| {
        if is_current(&shared, generation) {
            shared.recording.store(false, Ordering::Release);
            let check = shared.clone();
            setters.error.set_if(message.to_owned(), move || {
                check.generation.load(Ordering::Acquire) == generation
            });
            let check = shared.clone();
            setters.recording.set_if(false, move || {
                check.generation.load(Ordering::Acquire) == generation
            });
        }
    };
    let Some(device) = input_device(&device_id) else {
        fail(if device_id.is_empty() {
            "audio input isn't available"
        } else {
            "that microphone isn't connected"
        });

        return;
    };
    let Some(stream) = build(&device, shared.clone()) else {
        log_warning("audio: can't open the microphone");
        fail("can't open the microphone (is access allowed in Settings > Privacy?)");

        return;
    };

    if !is_current(&shared, generation) {
        return;
    }

    if stream.play().is_err() {
        fail("can't start the microphone");

        return;
    }

    let check = shared.clone();
    setters
        .recording
        .set_if(true, move || is_current(&check, generation));

    // Every so often what the UI thread shows is brought up to date.
    loop {
        match commands.recv_timeout(Duration::from_millis(66)) {
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if !is_current(&shared, generation) {
                    break;
                }

                let frames = shared
                    .samples
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .len()
                    / shared.channels;

                let check = shared.clone();
                setters
                    .duration
                    .set_if(frames as f64 / f64::from(shared.rate), move || {
                        is_current(&check, generation)
                    });
                let check = shared.clone();
                setters.level.set_if(
                    f32::from_bits(shared.peak.swap(0, Ordering::AcqRel)).clamp(0.0, 1.0),
                    move || is_current(&check, generation),
                );
            }
        }

        if !is_current(&shared, generation) {
            break;
        }
    }

    let _ = stream.pause();
}

fn build(device: &cpal::Device, shared: Arc<Shared>) -> Option<cpal::Stream> {
    let config = device
        .supported_input_configs()
        .ok()?
        .find(|config| config.sample_format() == cpal::SampleFormat::F32)?;
    let wanted = device.default_input_config().ok()?;
    let config = config
        .try_with_sample_rate(wanted.sample_rate())
        .unwrap_or_else(|| config.with_max_sample_rate());
    let device_channels = usize::from(config.channels());
    let mut resampler = Resampler::new(config.sample_rate().0, shared.rate, shared.channels as u16);
    let mut mixed = Vec::with_capacity(4096 * shared.channels);
    let mut block = Vec::with_capacity(4096 * shared.channels);

    device
        .build_input_stream(
            &config.config(),
            move |data: &[f32], _| {
                mixed.clear();
                remix_into(
                    data,
                    device_channels as u16,
                    shared.channels as u16,
                    &mut mixed,
                );
                block.clear();
                resampler.process(&mixed, &mut block);
                take(&shared, &block);
            },
            |error| log_warning(&format!("audio input: {error}")),
            None,
        )
        .ok()
}

/// Gives a block that was recorded to what keeps it and what wants it.
fn take(shared: &Shared, block: &[f32]) {
    let peak = block
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    let mut seen = f32::from_bits(shared.peak.load(Ordering::Relaxed));

    while peak > seen {
        match shared.peak.compare_exchange(
            seen.to_bits(),
            peak.to_bits(),
            Ordering::AcqRel,
            Ordering::Relaxed,
        ) {
            Ok(_) => break,
            Err(now) => seen = f32::from_bits(now),
        }
    }

    if shared.keeps
        && let Ok(mut samples) = shared.samples.try_lock()
    {
        if let Some(limit) = shared.max_samples {
            let room = limit.saturating_sub(samples.len());
            let take_len = (room / shared.channels) * shared.channels;
            let n = block.len().min(take_len);
            if n > 0 {
                samples.extend_from_slice(&block[..n]);
            }
        } else {
            samples.extend_from_slice(block);
        }
    }

    if shared.failed.load(Ordering::Acquire) {
        return;
    }

    if let Ok(mut guard) = shared.on_samples.try_lock()
        && let Some(function) = guard.as_mut()
    {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| function(block)));

        if let Err(payload) = result {
            shared.failed.store(true, Ordering::Release);
            deliver_foreign_exception(payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorder_before_recording_has_nothing_and_a_wav_of_a_header() {
        let recorder = AudioRecorder::new(AudioRecorderOptions {
            sample_rate: 16000,
            channels: 1,
            ..AudioRecorderOptions::default()
        });

        assert!(!recorder.is_recording());
        assert_eq!(recorder.duration(), 0.0);
        assert!(recorder.samples().is_empty());
        assert_eq!(recorder.sample_rate(), 16000);
        assert_eq!(recorder.channels(), 1);

        let wav = recorder.wav();

        assert_eq!(wav.len(), 44);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");

        // Stopping and clearing what never began is fine.
        recorder.stop();
        recorder.clear();
    }

    #[test]
    fn options_are_held_to_range() {
        let recorder = AudioRecorder::new(AudioRecorderOptions {
            sample_rate: 1,
            channels: 9,
            ..AudioRecorderOptions::default()
        });

        assert_eq!((recorder.sample_rate(), recorder.channels()), (8000, 2));
    }

    #[test]
    fn a_microphone_that_is_not_connected_is_an_error_and_nothing_records() {
        let _tasks = crate::UI_TASKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let recorder = AudioRecorder::new(AudioRecorderOptions {
            device_id: "no-such-input".to_owned(),
            ..AudioRecorderOptions::default()
        });

        recorder.start();

        let deadline = std::time::Instant::now() + Duration::from_secs(10);

        while recorder.error().is_empty() && std::time::Instant::now() < deadline {
            elg_core::ui_tasks::run_ui_tasks();
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(!recorder.is_recording());
        assert_eq!(recorder.error(), "that microphone isn't connected");
    }

    #[test]
    fn blocks_are_kept_and_given_to_the_function_and_the_peak_is_the_loudest() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let copy = heard.clone();
        let shared = Shared {
            rate: 8000,
            channels: 1,
            keeps: true,
            max_samples: Some(DEFAULT_MAX_SAMPLES),
            samples: Mutex::new(Vec::new()),
            peak: AtomicU32::new(0),
            on_samples: Mutex::new(Some(Box::new(move |block: &[f32]| {
                copy.lock().unwrap().extend_from_slice(block)
            }))),
            failed: AtomicBool::new(false),
            recording: AtomicBool::new(true),
            generation: AtomicU64::new(0),
        };

        take(&shared, &[0.1, -0.7, 0.3]);
        take(&shared, &[0.2]);

        assert_eq!(shared.samples.lock().unwrap().len(), 4);
        assert_eq!(heard.lock().unwrap().len(), 4);
        assert_eq!(f32::from_bits(shared.peak.load(Ordering::Relaxed)), 0.7);

        // Without keeping, memory does not grow.
        let unkept = Shared {
            keeps: false,
            ..Shared {
                rate: 8000,
                channels: 1,
                keeps: false,
                max_samples: Some(DEFAULT_MAX_SAMPLES),
                samples: Mutex::new(Vec::new()),
                peak: AtomicU32::new(0),
                on_samples: Mutex::new(None),
                failed: AtomicBool::new(false),
                recording: AtomicBool::new(true),
                generation: AtomicU64::new(0),
            }
        };

        take(&unkept, &[0.5; 100]);

        assert!(unkept.samples.lock().unwrap().is_empty());
    }

    #[test]
    fn a_recording_is_saved_as_a_wav_that_plays_as_a_sound() {
        let recorder = AudioRecorder::new(AudioRecorderOptions {
            sample_rate: 8000,
            channels: 1,
            ..AudioRecorderOptions::default()
        });

        take(&recorder.inner.shared, &[0.25; 4000]);

        assert!((recorder.seconds() - 0.5).abs() < 1e-9);

        let path = std::env::temp_dir().join(format!("elg-recording-{}.wav", std::process::id()));

        recorder.save_wav(&path).unwrap();

        let read = std::fs::read(&path).unwrap();

        assert_eq!(read.len(), 44 + 8000);

        std::fs::remove_file(&path).ok();

        let sound = recorder.sound().unwrap();

        assert!((sound.duration() - 0.5).abs() < 0.01);
        assert!(recorder.save_wav("/no/such/folder/x.wav").is_err());
    }
}
