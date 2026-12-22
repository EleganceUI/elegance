//! Live sound: an output that the app fills with samples, from a queue it writes or a function the
//! output calls.

use crate::decode::{Resampler, remix_into};
use crate::devices::output_device;
use crate::remote::Remote;
use cpal::traits::{DeviceTrait, StreamTrait};
use elg_core::{log_warning, ui_tasks::deliver_foreign_exception};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

/// Fills a block of the output, interleaved, between -1 and 1, before it is given: the block is
/// zero to begin with. It runs on the thread of the audio, and must not wait.
pub type RenderFn = Box<dyn FnMut(&mut [f32]) + Send>;

/// How a stream is made.
pub struct AudioStreamOptions {
    /// The output to use, or none for the default, which the stream follows. An id that is not a
    /// device that is connected gives a stream that plays nowhere, with an error.
    pub device_id: String,
    /// Frames a second, held to 8,000 to 192,000.
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// Called for each block the output needs. A function that panics makes the stream silent for
    /// good, and the panic is raised again on the UI thread.
    pub on_render: Option<RenderFn>,
}

impl Default for AudioStreamOptions {
    fn default() -> Self {
        Self {
            device_id: String::new(),
            sample_rate: 48000,
            channels: 2,
            on_render: None,
        }
    }
}

/// What a stream and its thread share.
struct Shared {
    rate: u32,
    channels: usize,
    /// About a second of samples written and not yet played: the oldest go when there are more.
    queue: Mutex<VecDeque<f32>>,
    volume: AtomicU32,
    render: Mutex<Option<RenderFn>>,
    /// The function of the app panicked: nothing is played from it again.
    failed: AtomicBool,
}

impl Shared {
    fn capacity(&self) -> usize {
        self.rate as usize * self.channels
    }
}

enum Control {
    Start,
    Stop,
    Close,
}

/// A stream of sound out. Copies write to the same stream; it ends when the last is gone.
#[derive(Clone)]
pub struct AudioStream {
    inner: std::rc::Rc<StreamInner>,
}

struct StreamInner {
    shared: Arc<Shared>,
    control: Sender<Control>,
    error: Remote<String>,
}

impl Drop for StreamInner {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Close);
    }
}

/// Writes to a stream from any thread.
#[derive(Clone)]
pub struct StreamWriter {
    shared: Arc<Shared>,
}

impl StreamWriter {
    /// Queues interleaved samples to play. A stream with a function to render does not play them.
    /// The queue holds a second: when it is full the oldest samples go.
    pub fn write(&self, samples: &[f32]) {
        if self
            .shared
            .render
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            return;
        }

        let mut queue = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());

        queue.extend(samples);

        let capacity = self.shared.capacity();

        if queue.len() > capacity {
            let excess = queue.len() - capacity;

            queue.drain(..excess);
        }
    }
}

impl AudioStream {
    /// Makes the stream and starts it. A failure is in [`error`](Self::error), not here.
    pub fn new(options: AudioStreamOptions) -> Self {
        let rate = options.sample_rate.clamp(8000, 192_000);
        let channels = usize::from(options.channels.clamp(1, 2));
        let shared = Arc::new(Shared {
            rate,
            channels,
            queue: Mutex::new(VecDeque::new()),
            volume: AtomicU32::new(1.0_f32.to_bits()),
            render: Mutex::new(options.on_render),
            failed: AtomicBool::new(false),
        });
        let error = Remote::new(String::new());
        let (control, commands) = channel();
        let setter = error.setter();
        let thread_shared = shared.clone();
        let device_id = options.device_id;

        let spawned = std::thread::Builder::new()
            .name("Elegance audio stream".to_owned())
            .spawn(move || run_output(thread_shared, device_id, commands, setter));

        if spawned.is_err() {
            error.set("can't open the audio output".to_owned());
        }

        Self {
            inner: std::rc::Rc::new(StreamInner {
                shared,
                control,
                error,
            }),
        }
    }

    /// What writes from other threads.
    pub fn writer(&self) -> StreamWriter {
        StreamWriter {
            shared: self.inner.shared.clone(),
        }
    }

    /// See [`StreamWriter::write`].
    pub fn write(&self, samples: &[f32]) {
        self.writer().write(samples);
    }

    /// Drops what is queued.
    pub fn clear(&self) {
        self.inner
            .shared
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// How many frames are queued.
    pub fn queued_frames(&self) -> usize {
        self.inner
            .shared
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
            / self.inner.shared.channels
    }

    /// The gain of the whole output, 1 as it is; below 0 or not finite is silence.
    pub fn set_volume(&self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.max(0.0)
        } else {
            0.0
        };

        self.inner
            .shared
            .volume
            .store(volume.to_bits(), Ordering::Relaxed);
    }

    pub fn start(&self) {
        let _ = self.inner.control.send(Control::Start);
    }

    pub fn stop(&self) {
        let _ = self.inner.control.send(Control::Stop);
    }

    /// What is wrong, or an empty text. A read that effects and computed values depend on.
    pub fn error(&self) -> String {
        self.inner.error.get()
    }

    pub fn sample_rate(&self) -> u32 {
        self.inner.shared.rate
    }

    pub fn channels(&self) -> u16 {
        self.inner.shared.channels as u16
    }
}

/// Opens the output and plays what the stream holds, until it is closed.
fn run_output(
    shared: Arc<Shared>,
    device_id: String,
    commands: std::sync::mpsc::Receiver<Control>,
    error: crate::remote::RemoteSetter<String>,
) {
    let Some(device) = output_device(&device_id) else {
        error.set(
            if device_id.is_empty() {
                "audio output isn't available"
            } else {
                "that output isn't connected"
            }
            .to_owned(),
        );
        wait_for_close(&commands);

        return;
    };

    let Some(stream) = build(&device, shared) else {
        error.set("can't open the audio output".to_owned());
        wait_for_close(&commands);

        return;
    };

    if stream.play().is_err() {
        error.set("can't start the audio output".to_owned());
    }

    while let Ok(command) = commands.recv() {
        match command {
            Control::Start => {
                if stream.play().is_err() {
                    error.set("can't start the audio output".to_owned());
                }
            }
            Control::Stop => {
                let _ = stream.pause();
            }
            Control::Close => return,
        }
    }
}

fn wait_for_close(commands: &std::sync::mpsc::Receiver<Control>) {
    while let Ok(command) = commands.recv() {
        if matches!(command, Control::Close) {
            return;
        }
    }
}

/// The output stream of `device`, which gets what `shared` makes, brought to what the device wants.
fn build(device: &cpal::Device, shared: Arc<Shared>) -> Option<cpal::Stream> {
    let config = device
        .supported_output_configs()
        .ok()?
        .find(|config| config.sample_format() == cpal::SampleFormat::F32)?;
    let wanted = device.default_output_config().ok()?;
    let config = config
        .try_with_sample_rate(wanted.sample_rate())
        .unwrap_or_else(|| config.with_max_sample_rate());
    let device_channels = usize::from(config.channels());
    let device_rate = config.sample_rate().0;
    let mut pipe = Pipe::new(shared, device_rate, device_channels);

    device
        .build_output_stream(
            &config.config(),
            move |data: &mut [f32], _| pipe.fill(data),
            |error| log_warning(&format!("audio output: {error}")),
            None,
        )
        .ok()
}

/// What turns the samples of a stream into those of a device.
struct Pipe {
    shared: Arc<Shared>,
    device_channels: usize,
    /// Number of active channels produced per frame (1 or 2), copied into the leading channels of
    /// multichannel devices.
    out_channels: usize,
    resampler: Resampler,
    /// Preallocated scratch buffers reused on the real-time audio callback thread.
    block: Vec<f32>,
    resampled: Vec<f32>,
    mixed: Vec<f32>,
    /// Frames made for the device that were not given yet, interleaved by `out_channels`.
    pending: VecDeque<f32>,
}

/// How many frames of the stream are made at a time.
const BLOCK: usize = 480;

impl Pipe {
    fn new(shared: Arc<Shared>, device_rate: u32, device_channels: usize) -> Self {
        let device_channels = device_channels.max(1);
        let out_channels = device_channels.clamp(1, 2);
        let resampler = Resampler::new(shared.rate, device_rate, shared.channels as u16);
        let block_len = BLOCK * shared.channels;

        Self {
            shared,
            device_channels,
            out_channels,
            resampler,
            block: vec![0.0_f32; block_len],
            resampled: Vec::with_capacity(block_len * 4),
            mixed: Vec::with_capacity(block_len * 4),
            pending: VecDeque::with_capacity(block_len * 4),
        }
    }

    fn fill(&mut self, data: &mut [f32]) {
        let frames_needed = data.len() / self.device_channels;
        let samples_needed = frames_needed * self.out_channels;

        while self.pending.len() < samples_needed {
            self.fill_next_block();
            self.resampled.clear();
            self.resampler.process(&self.block, &mut self.resampled);
            self.mixed.clear();
            remix_into(
                &self.resampled,
                self.shared.channels as u16,
                self.out_channels as u16,
                &mut self.mixed,
            );
            self.pending.extend(self.mixed.iter().copied());
        }

        let volume = f32::from_bits(self.shared.volume.load(Ordering::Relaxed));

        data.fill(0.0);

        for frame in data.chunks_exact_mut(self.device_channels) {
            for sample in &mut frame[..self.out_channels] {
                *sample = self.pending.pop_front().unwrap_or(0.0) * volume;
            }
        }
    }

    /// Fills `self.block` from the render callback or queue without blocking the audio callback
    /// thread on lock contention.
    fn fill_next_block(&mut self) {
        self.block.fill(0.0);

        if self.shared.failed.load(Ordering::Acquire) {
            return;
        }

        if let Ok(mut render) = self.shared.render.try_lock() {
            if let Some(function) = render.as_mut() {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    function(&mut self.block)
                }));

                if let Err(payload) = result {
                    self.shared.failed.store(true, Ordering::Release);
                    deliver_foreign_exception(payload);
                    self.block.fill(0.0);
                }

                return;
            }
        } else {
            return;
        }

        if let Ok(mut queue) = self.shared.queue.try_lock() {
            for sample in self.block.iter_mut() {
                match queue.pop_front() {
                    Some(value) => *sample = value,
                    None => break,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An output that is not there, so that a stream made for it always fails to open.
    const NO_OUTPUT: &str = "no-such-output";

    /// Waits until the thread of `stream` has told the UI thread that it could not open its output. That task is
    /// posted from the thread, at a time that nothing in the test decides, and the queue of tasks is the process's: a
    /// test that leaves it to come later hands it to whichever test runs then, and that test finds a task that is
    /// not its own. The caller holds `UI_TASKS`, so that no other test runs tasks meanwhile.
    fn wait_for_the_error(stream: &AudioStream) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);

        while stream.error().is_empty() && std::time::Instant::now() < deadline {
            elg_core::ui_tasks::run_ui_tasks();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        assert_eq!(stream.error(), "that output isn't connected");
    }

    #[test]
    fn options_are_held_to_what_a_stream_can_be() {
        let _tasks = crate::UI_TASKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let stream = AudioStream::new(AudioStreamOptions {
            device_id: NO_OUTPUT.to_owned(),
            sample_rate: 1,
            channels: 9,
            ..AudioStreamOptions::default()
        });

        assert_eq!(stream.sample_rate(), 8000);
        assert_eq!(stream.channels(), 2);

        let loud = AudioStream::new(AudioStreamOptions {
            device_id: NO_OUTPUT.to_owned(),
            sample_rate: 1_000_000,
            channels: 0,
            ..AudioStreamOptions::default()
        });

        assert_eq!(loud.sample_rate(), 192_000);
        assert_eq!(loud.channels(), 1);

        wait_for_the_error(&stream);
        wait_for_the_error(&loud);
    }

    #[test]
    fn a_stream_for_an_output_that_is_not_connected_says_so_and_queues_about_a_second() {
        let _tasks = crate::UI_TASKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let stream = AudioStream::new(AudioStreamOptions {
            device_id: NO_OUTPUT.to_owned(),
            sample_rate: 8000,
            channels: 2,
            on_render: None,
        });

        wait_for_the_error(&stream);

        stream.write(&vec![0.1; 3000 * 2]);
        assert_eq!(stream.queued_frames(), 3000);

        // A second at 8000 frames a second: the oldest go.
        stream.write(&vec![0.1; 7000 * 2]);
        assert_eq!(stream.queued_frames(), 8000);

        stream.clear();
        assert_eq!(stream.queued_frames(), 0);
    }

    #[test]
    fn a_stream_with_a_function_to_render_does_not_queue_what_is_written() {
        let _tasks = crate::UI_TASKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let stream = AudioStream::new(AudioStreamOptions {
            device_id: NO_OUTPUT.to_owned(),
            on_render: Some(Box::new(|block| block.fill(0.25))),
            ..AudioStreamOptions::default()
        });

        stream.write(&[0.5; 100]);

        assert_eq!(stream.queued_frames(), 0);

        wait_for_the_error(&stream);
    }

    #[test]
    fn the_pipe_gives_the_device_what_the_queue_holds_then_silence_with_the_volume_on_it() {
        let shared = Arc::new(Shared {
            rate: 8000,
            channels: 1,
            queue: Mutex::new(VecDeque::from(vec![0.5; 4])),
            volume: AtomicU32::new(0.5_f32.to_bits()),
            render: Mutex::new(None),
            failed: AtomicBool::new(false),
        });
        let mut pipe = Pipe::new(shared, 8000, 2);
        let mut out = [9.0_f32; 12];

        pipe.fill(&mut out);

        // Four frames of 0.5 at half volume on both of the device's channels, then silence. (The
        // resampler holds the last frame back, so one frame of the four is the one to come.)
        let heard = out
            .iter()
            .filter(|sample| (**sample - 0.25).abs() < 1e-6)
            .count();

        assert!((6..=8).contains(&heard), "{out:?}");
        assert!(out[10..].iter().all(|sample| *sample == 0.0), "{out:?}");
    }

    #[test]
    fn a_function_that_panics_makes_the_stream_silent_for_good() {
        let _tasks = crate::UI_TASKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let shared = Arc::new(Shared {
            rate: 8000,
            channels: 1,
            queue: Mutex::new(VecDeque::new()),
            volume: AtomicU32::new(1.0_f32.to_bits()),
            render: Mutex::new(Some(Box::new(|_| panic!("a bug of the app")))),
            failed: AtomicBool::new(false),
        });
        let mut pipe = Pipe::new(shared.clone(), 8000, 1);
        let mut out = [1.0_f32; 64];

        pipe.fill(&mut out);

        assert!(out.iter().all(|sample| *sample == 0.0));
        assert!(shared.failed.load(Ordering::Acquire));

        // The panic goes to the UI thread's tasks, where it is reported or raised.
        let _ = std::panic::catch_unwind(elg_core::ui_tasks::run_ui_tasks);
    }

    #[test]
    fn the_pipe_expands_stereo_onto_the_first_two_channels_of_a_multichannel_device() {
        let shared = Arc::new(Shared {
            rate: 8000,
            channels: 2,
            queue: Mutex::new(VecDeque::from(vec![
                0.5, -0.5, 0.5, -0.5, 0.5, -0.5, 0.5, -0.5,
            ])),
            volume: AtomicU32::new(1.0_f32.to_bits()),
            render: Mutex::new(None),
            failed: AtomicBool::new(false),
        });
        // 6-channel (5.1) device at the same sample rate.
        let mut pipe = Pipe::new(shared, 8000, 6);
        let mut out = [9.0_f32; 6 * 3];

        pipe.fill(&mut out);

        for frame in out.chunks_exact(6) {
            assert!((frame[0] - 0.5).abs() < 1e-5, "{frame:?}");
            assert!((frame[1] + 0.5).abs() < 1e-5, "{frame:?}");
            assert!(frame[2..].iter().all(|&s| s == 0.0), "{frame:?}");
        }
    }
}
