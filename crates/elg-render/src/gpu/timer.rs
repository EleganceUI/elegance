//! How long the GPU took to draw a frame of a window, where the device can tell (timestamp queries): from a mark written
//! before the first work of the drawing to one written after its last. The copy of the frame into the window's image
//! that follows (one quad over the window) and the wait for that image are not in it; the moments that the GPU waits for
//! the next piece of the drawing are.
//!
//! The marks are read back without waiting: they are resolved only once the GPU says it is done with the work that wrote
//! them (on some devices, as Apple's, a mark is not in the query set before), and a frame is timed only once the marks
//! of the one before it have been read. The number is that of a recent frame, a frame or two old, and nothing waits
//! for the GPU for it.

use super::GpuContext;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Where the marks are: none are being taken.
const IDLE: u8 = 0;
/// The last mark of a frame was written, and the GPU has not done that work yet.
const WRITING: u8 = 1;
/// The GPU did the work that wrote the marks: they can be resolved.
const WRITTEN: u8 = 2;
/// Mapping was asked for, and has not come.
const MAPPING: u8 = 3;
/// Mapped: the marks can be read.
const MAPPED: u8 = 4;
/// The mapping failed: the buffer is not mapped, and is used again.
const FAILED: u8 = 5;

/// How many marks a frame has: before and after its drawing.
const MARKS: u32 = 2;

/// The marks, of 8 bytes each.
const MARKS_SIZE: u64 = MARKS as u64 * 8;

/// A compute shader that does nothing: a pass with nothing in it is not made at all by some backends (Metal), and writes
/// no marks, so each pass that marks dispatches this once.
const NOTHING: &str = "@compute @workgroup_size(1) fn main() {}";

/// The marks of one window's frames, and the last time they came to.
pub struct GpuTimer {
    marks: wgpu::QuerySet,
    nothing: wgpu::ComputePipeline,
    resolved: wgpu::Buffer,
    readback: Arc<wgpu::Buffer>,
    state: Arc<AtomicU8>,
    /// Nanoseconds of a tick of the timestamps.
    period: f32,
    /// A frame's first mark was written and its last not yet.
    open: bool,
    /// The device the marks were made for.
    generation: u64,
    last_micros: u32,
}

impl GpuTimer {
    /// A timer for frames drawn on `context`, where its device has timestamp queries; none where it has not.
    pub fn new(context: &GpuContext) -> Option<Self> {
        let device = &context.device;

        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }

        let marks = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("frame timing"),
            ty: wgpu::QueryType::Timestamp,
            count: MARKS,
        });
        let resolved = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame timing, resolved"),
            size: MARKS_SIZE,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("frame timing"),
            source: wgpu::ShaderSource::Wgsl(NOTHING.into()),
        });
        let nothing = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("frame timing"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: context.pipeline_cache(),
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame timing, read back"),
            size: MARKS_SIZE,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Some(Self {
            marks,
            nothing,
            resolved,
            readback: Arc::new(readback),
            state: Arc::new(AtomicU8::new(IDLE)),
            period: context.queue.get_timestamp_period(),
            open: false,
            generation: context.generation(),
            last_micros: 0,
        })
    }

    /// Whether the timer was made for the device of `context`; one that was not is made again.
    pub fn fits(&self, context: &GpuContext) -> bool {
        self.generation == context.generation()
    }

    /// Before the first work of a frame: writes its first mark into `encoder`, if the marks of the
    /// frame before have been read.
    pub fn begin_in(&mut self, encoder: &mut wgpu::CommandEncoder) -> bool {
        if self.open || self.state.load(Ordering::Acquire) != IDLE {
            return false;
        }

        self.mark_in(encoder, 0);
        self.open = true;

        true
    }

    /// After the last work of the drawing of a frame: writes its last mark into `encoder`. Call
    /// [`finish_submitted`](Self::finish_submitted) once `encoder` is submitted.
    pub fn end_in(&mut self, encoder: &mut wgpu::CommandEncoder) -> bool {
        if !self.open {
            return false;
        }

        self.open = false;
        self.mark_in(encoder, MARKS - 1);

        true
    }

    /// Marks the timestamps as submitted on `context`'s queue so they are resolved once the GPU
    /// completes the work.
    pub fn finish_submitted(&mut self, context: &GpuContext) {
        let state = self.state.clone();

        state.store(WRITING, Ordering::Release);
        context.queue.on_submitted_work_done(move || {
            let _ = state.compare_exchange(WRITING, WRITTEN, Ordering::AcqRel, Ordering::Acquire);
        });
    }

    /// Before the first work of a frame: writes its first mark, if the marks of the frame before have been read.
    pub fn begin(&mut self, context: &GpuContext) {
        if self.open || self.state.load(Ordering::Acquire) != IDLE {
            return;
        }

        self.mark(context, 0);
        self.open = true;
    }

    /// After the last work of the drawing of a frame: writes its last mark and asks for the marks to be read.
    pub fn end(&mut self, context: &GpuContext) {
        if !self.open {
            return;
        }

        self.open = false;
        self.mark(context, MARKS - 1);
        self.finish_submitted(context);
    }

    /// Copies the marks that the GPU wrote to where they are read, and asks for them to be mapped.
    fn resolve(&self, context: &GpuContext) {
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame timing, resolve"),
            });

        encoder.resolve_query_set(&self.marks, 0..MARKS, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &self.readback, 0, MARKS_SIZE);
        context.queue.submit([encoder.finish()]);

        let state = self.state.clone();

        state.store(MAPPING, Ordering::Release);
        self.readback
            .map_async(wgpu::MapMode::Read, .., move |mapped| {
                state.store(
                    if mapped.is_ok() { MAPPED } else { FAILED },
                    Ordering::Release,
                );
            });
    }

    /// The frame whose first mark was written drew nothing: it is not timed, and the next frame begins again.
    pub fn cancel(&mut self) {
        self.open = false;
    }

    /// The GPU time of the last frame whose marks have been read, in microseconds; 0 before any has.
    pub fn last_micros(&mut self, context: &GpuContext) -> u32 {
        // Callbacks of mappings are run when the device is polled; this does not wait.
        let _ = context.device.poll(wgpu::PollType::Poll);

        match self.state.load(Ordering::Acquire) {
            WRITTEN => self.resolve(context),
            MAPPED => {
                self.last_micros = self.read();
                self.readback.unmap();
                self.state.store(IDLE, Ordering::Release);
            }
            FAILED => self.state.store(IDLE, Ordering::Release),
            _ => {}
        }

        self.last_micros
    }

    /// Writes the mark `index` into `encoder` in a pass that does nothing else.
    fn mark_in(&self, encoder: &mut wgpu::CommandEncoder, index: u32) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("frame timing"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &self.marks,
                beginning_of_pass_write_index: Some(index),
                end_of_pass_write_index: None,
            }),
        });

        pass.set_pipeline(&self.nothing);
        pass.dispatch_workgroups(1, 1, 1);
    }

    /// Writes the mark `index` in a pass of its own, which does nothing else.
    fn mark(&self, context: &GpuContext, index: u32) {
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame timing"),
            });

        self.mark_in(&mut encoder, index);

        context.queue.submit([encoder.finish()]);
    }

    /// The span of the drawing, in microseconds; 0 for marks that make no sense (a device that reset its clock between
    /// them).
    fn read(&self) -> u32 {
        let Ok(bytes) = self.readback.slice(..).get_mapped_range() else {
            return 0;
        };
        let tick = |at: usize| {
            let mut word = [0_u8; 8];

            word.copy_from_slice(&bytes[at..at + 8]);
            u64::from_le_bytes(word)
        };
        let ticks = tick(8).saturating_sub(tick(0));
        let nanoseconds = ticks as f64 * f64::from(self.period);

        (nanoseconds / 1000.0).min(f64::from(u32::MAX)) as u32
    }
}
