//! Frames of video: what a renderer is given to draw, and the snapshot it takes of each source for
//! one frame.

use crate::display::{Command, Scene, visit_commands};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// How the bytes of a frame are laid out. Every format has 8 bits per sample and no row padding;
/// the top row comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    /// Blue, green, red, alpha, 4 bytes a pixel. Alpha is ignored: the frame is opaque.
    Bgra,
    /// A plane of luma, then one plane of interleaved blue and red chroma, each of them at half the
    /// width and height rounded up.
    Nv12,
    /// Luma, blue chroma, luma, red chroma, 4 bytes for each two pixels of a row. The width is even.
    Yuy2,
    /// A plane of luma, then a plane of blue chroma and one of red, at half the width and height
    /// rounded up.
    I420,
}

/// Canonical Y'CbCr-to-R'G'B' matrix weights derived from `(Kr, Kb)`:
/// `R = Y + r_v * V`, `G = Y - g_u * U - g_v * V`, `B = Y + b_u * U`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YuvCoefficients {
    pub r_v: f32,
    pub g_u: f32,
    pub g_v: f32,
    pub b_u: f32,
}

impl YuvCoefficients {
    /// Packs the four coefficients as `[r_v, g_u, g_v, b_u]` for GPU uniforms.
    pub const fn to_array(self) -> [f32; 4] {
        [self.r_v, self.g_u, self.g_v, self.b_u]
    }
}

/// The coefficients that turn luma and chroma into red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YuvMatrix {
    Bt601,
    Bt709,
}

impl YuvMatrix {
    /// The matrix usual for a picture of this height: BT.709 from 720 rows up, BT.601 below.
    pub fn for_height(height: u32) -> Self {
        if height >= 720 {
            Self::Bt709
        } else {
            Self::Bt601
        }
    }

    /// Canonical matrix coefficients shared between CPU conversion and the GPU conversion shader.
    pub fn coefficients(self) -> YuvCoefficients {
        let (kr, kb): (f32, f32) = match self {
            Self::Bt709 => (0.2126, 0.0722),
            Self::Bt601 => (0.299, 0.114),
        };
        let kg = 1.0 - kr - kb;

        YuvCoefficients {
            r_v: 2.0 * (1.0 - kr),
            g_u: 2.0 * kb * (1.0 - kb) / kg,
            g_v: 2.0 * kr * (1.0 - kr) / kg,
            b_u: 2.0 * (1.0 - kb),
        }
    }

    /// Returns `(y_offset, y_scale, c_scale)` for turning 8-bit luma/chroma samples into
    /// normalized `Y` (`0..=1`) and `U`/`V` (`-0.5..=0.5`).
    pub const fn range_params(full_range: bool) -> (f32, f32, f32) {
        if full_range {
            (0.0, 1.0 / 255.0, 1.0 / 255.0)
        } else {
            (16.0, 1.0 / 219.0, 1.0 / 224.0)
        }
    }

    /// Converts 8-bit `(y, cb, cr)` into unclamped display `[r, g, b]` in `0.0..=1.0`.
    pub fn to_rgb(self, y: u8, cb: u8, cr: u8, full_range: bool) -> [f32; 3] {
        let (y_offset, y_scale, c_scale) = Self::range_params(full_range);
        let c = self.coefficients();
        let luma = (f32::from(y) - y_offset) * y_scale;
        let u = (f32::from(cb) - 128.0) * c_scale;
        let v = (f32::from(cr) - 128.0) * c_scale;

        [
            luma + c.r_v * v,
            luma - c.g_u * u - c.g_v * v,
            luma + c.b_u * u,
        ]
    }
}

/// One frame of video held in memory.
#[derive(Debug, Clone)]
pub struct VideoFrame {
    /// The source it came from, as [`FrameSource::id`](crate::display::FrameSource::id) names it.
    pub source: u64,
    /// Changes with every new frame of the source.
    pub frame_id: u64,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    /// Ignored by [`PixelFormat::Bgra`].
    pub matrix: YuvMatrix,
    /// Whether luma and chroma use all 256 values, and not 16 to 235 and 16 to 240.
    pub full_range: bool,
    pub pixels: Arc<[u8]>,
    /// For a frame that is in GPU memory a producer made, which holds the frame as long as it is
    /// drawn or kept, and gives it back after: `pixels` are then empty.
    pub external: Option<Arc<crate::display::ArmedFrame>>,
}

impl VideoFrame {
    /// The bytes a frame of this format and size holds, or `None` if the size overflows `usize`.
    pub fn checked_packed_size(format: PixelFormat, width: u32, height: u32) -> Option<usize> {
        let (w, h) = (u64::from(width), u64::from(height));
        let pixels = w.checked_mul(h)?;
        let chroma = w.div_ceil(2).checked_mul(h.div_ceil(2))?;
        let bytes = match format {
            PixelFormat::Bgra => pixels.checked_mul(4)?,
            PixelFormat::Yuy2 => pixels.checked_mul(2)?,
            PixelFormat::Nv12 | PixelFormat::I420 => pixels.checked_add(chroma.checked_mul(2)?)?,
        };
        usize::try_from(bytes).ok()
    }

    /// The bytes a frame of this format and size holds, saturating to `usize::MAX` on overflow.
    pub fn packed_size(format: PixelFormat, width: u32, height: u32) -> usize {
        Self::checked_packed_size(format, width, height).unwrap_or(usize::MAX)
    }

    /// Whether the frame can be drawn: it has an area, enough bytes, and the width its format
    /// needs.
    pub fn is_drawable(&self) -> bool {
        if self.external.is_some() {
            return self.width > 0 && self.height > 0;
        }

        let even = self.format != PixelFormat::Yuy2 || self.width.is_multiple_of(2);

        self.width > 0
            && self.height > 0
            && even
            && Self::checked_packed_size(self.format, self.width, self.height)
                .is_some_and(|need| self.pixels.len() >= need)
    }
}

static NEXT_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

/// A number no other source of this process has had, for [`FrameSource::id`](crate::display::FrameSource::id).
pub fn next_source_id() -> u64 {
    NEXT_SOURCE_ID.fetch_add(1, Ordering::Relaxed)
}

/// A frame to put in a [`FrameSlot`]. Rows are packed, with no padding, the top one first.
#[derive(Debug, Clone)]
pub struct FrameData {
    pub format: PixelFormat,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
    /// The matrix of a YUV picture, or none for the one usual for its height.
    pub matrix: Option<YuvMatrix>,
    pub full_range: bool,
}

type Waker = Weak<dyn Fn() + Send + Sync>;

/// What a slot holds, changed together under one lock.
struct SlotState {
    frame: Option<VideoFrame>,
    /// The number of the newest frame, 0 when there has been none.
    version: u64,
}

/// A source of frames that any thread fills: it keeps the newest frame, and says when there is a
/// new one. Cameras, players and apps push into one; the renderer reads it as a [`FrameSource`].
pub struct FrameSlot {
    id: u64,
    state: Mutex<SlotState>,
    /// The version of `state`, to read it without waiting for a thread that is pushing.
    version: AtomicU64,
    /// What to call when there is a new frame. Dropped when whoever asked has gone.
    wakers: Mutex<Vec<Waker>>,
}

impl FrameSlot {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            id: next_source_id(),
            state: Mutex::new(SlotState {
                frame: None,
                version: 0,
            }),
            version: AtomicU64::new(0),
            wakers: Mutex::new(Vec::new()),
        })
    }

    /// Shows `data` as the newest frame. A frame that has no area, or fewer bytes than its format
    /// takes, is ignored, and the result says so. YUV pictures take BT.709 from 720 rows up and
    /// BT.601 below, unless the data names a matrix.
    pub fn push(&self, data: FrameData) -> bool {
        let frame = VideoFrame {
            source: self.id,
            frame_id: 0,
            width: data.width,
            height: data.height,
            format: data.format,
            matrix: data
                .matrix
                .unwrap_or_else(|| YuvMatrix::for_height(data.height)),
            full_range: data.full_range,
            pixels: data.pixels,
            external: None,
        };

        if !frame.is_drawable() {
            return false;
        }

        // The frame that was there may be one that gives its memory back as it goes: after the lock.
        drop(self.publish(frame));

        true
    }

    /// Shows a frame that is in GPU memory as the newest, and gives back the one there was, for the
    /// caller to let go of when it holds no lock: what a release does must not wait for the slot.
    pub fn push_external(
        &self,
        frame: Arc<crate::display::ArmedFrame>,
        width: u32,
        height: u32,
    ) -> Option<VideoFrame> {
        self.publish(VideoFrame {
            source: self.id,
            frame_id: 0,
            width,
            height,
            format: PixelFormat::Bgra,
            matrix: YuvMatrix::Bt709,
            full_range: true,
            pixels: Arc::from(Vec::new()),
            external: Some(frame),
        })
    }

    /// Keeps `frame` as the newest, with the number the slot gives it, and gives back the one that
    /// was there.
    fn publish(&self, mut frame: VideoFrame) -> Option<VideoFrame> {
        // The number is given where the frame is kept, so that two threads never publish the same.
        let before = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());

            state.version += 1;
            frame.frame_id = state.version;
            self.version.store(state.version, Ordering::Release);

            state.frame.replace(frame)
        };

        self.wake();

        before
    }

    /// Shows nothing but black until the next frame.
    pub fn clear(&self) {
        let before = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());

            // A number that was not a frame's before, so that what drew the last one draws again.
            state.version += 1;
            self.version.store(state.version, Ordering::Release);

            state.frame.take()
        };

        drop(before);

        self.wake();
    }

    fn wake(&self) {
        let active: Vec<Arc<dyn Fn() + Send + Sync>> = {
            let mut wakers = self.wakers.lock().unwrap_or_else(|e| e.into_inner());
            let mut active = Vec::with_capacity(wakers.len());

            wakers.retain(|waker| match waker.upgrade() {
                Some(wake) => {
                    active.push(wake);

                    true
                }
                None => false,
            });

            active
        };

        for wake in active {
            wake();
        }
    }
}

impl std::fmt::Debug for FrameSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameSlot").field("id", &self.id).finish()
    }
}

impl crate::display::FrameSource for FrameSlot {
    fn id(&self) -> u64 {
        self.id
    }

    fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn frame(&self) -> Option<VideoFrame> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .frame
            .clone()
    }

    fn watch(&self, wake: &Arc<dyn Fn() + Send + Sync>) {
        self.wakers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::downgrade(wake));
    }
}

/// The sources a scene draws, each once, wherever they are in it.
pub fn sources_of(scene: &Scene) -> Vec<Arc<dyn crate::display::FrameSource>> {
    let mut found: Vec<Arc<dyn crate::display::FrameSource>> = Vec::new();

    visit_commands(&scene.commands, &mut |command| {
        if let Command::Video(video) = command
            && !found.iter().any(|source| source.id() == video.source.id())
        {
            found.push(video.source.clone());
        }
    });

    found
}

/// The current frame of each source a scene draws, taken once so that every part of one frame is
/// drawn from the same picture however many frames arrive meanwhile.
#[derive(Debug, Clone, Default)]
pub struct VideoFrames {
    frames: HashMap<u64, Option<VideoFrame>>,
}

impl VideoFrames {
    /// The frames of the sources `scene` draws, wherever they are in it.
    pub fn of(scene: &Scene) -> Self {
        let mut frames = Self::default();

        visit_commands(&scene.commands, &mut |command| {
            if let Command::Video(video) = command {
                let source = &video.source;

                frames
                    .frames
                    .entry(source.id())
                    .or_insert_with(|| source.frame());
            }
        });

        frames
    }

    /// The frame taken for `source`, if it had one.
    pub fn get(&self, source: u64) -> Option<&VideoFrame> {
        self.frames.get(&source)?.as_ref()
    }

    /// The sources there are frames for, each with its frame's id, or none.
    pub fn ids(&self) -> impl Iterator<Item = (u64, Option<u64>)> + '_ {
        self.frames
            .iter()
            .map(|(source, frame)| (*source, frame.as_ref().map(|f| f.frame_id)))
    }

    /// Whether a frame was taken for `source` at all, even one that is empty.
    pub fn has(&self, source: u64) -> bool {
        self.frames.contains_key(&source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_sizes_round_the_chroma_up() {
        use PixelFormat::*;

        assert_eq!(VideoFrame::packed_size(Bgra, 3, 2), 24);
        assert_eq!(VideoFrame::packed_size(Yuy2, 4, 2), 16);
        assert_eq!(VideoFrame::packed_size(Nv12, 4, 4), 16 + 2 * 4);
        assert_eq!(VideoFrame::packed_size(I420, 3, 3), 9 + 2 * 4);
        assert_eq!(VideoFrame::packed_size(Nv12, 1, 1), 1 + 2);
    }

    #[test]
    fn a_frame_is_drawable_with_an_area_enough_bytes_and_an_even_yuy2_width() {
        let frame = |format, width, height, len| VideoFrame {
            source: 1,
            frame_id: 1,
            width,
            height,
            format,
            matrix: YuvMatrix::Bt601,
            full_range: false,
            pixels: vec![0; len].into(),
            external: None,
        };

        assert!(frame(PixelFormat::Bgra, 2, 2, 16).is_drawable());
        assert!(!frame(PixelFormat::Bgra, 2, 2, 15).is_drawable());
        assert!(!frame(PixelFormat::Bgra, 0, 2, 16).is_drawable());
        assert!(!frame(PixelFormat::Yuy2, 3, 2, 12).is_drawable());
        assert!(frame(PixelFormat::Yuy2, 4, 2, 16).is_drawable());
    }

    #[test]
    fn the_matrix_follows_the_height() {
        assert_eq!(YuvMatrix::for_height(576), YuvMatrix::Bt601);
        assert_eq!(YuvMatrix::for_height(720), YuvMatrix::Bt709);
    }

    #[test]
    fn yuv_coefficients_convert_neutral_luma_and_studio_red_consistently() {
        let white = YuvMatrix::Bt709.to_rgb(235, 128, 128, false);
        assert!(white.iter().all(|c| (*c - 1.0).abs() < 1e-4), "{white:?}");

        let black = YuvMatrix::Bt601.to_rgb(16, 128, 128, false);
        assert!(black.iter().all(|c| c.abs() < 1e-4), "{black:?}");

        let bt601 = YuvMatrix::Bt601.coefficients();
        let bt709 = YuvMatrix::Bt709.coefficients();
        assert!((bt601.r_v - 1.402).abs() < 1e-4);
        assert!((bt709.r_v - 1.5748).abs() < 1e-4);
    }

    #[test]
    fn source_ids_are_never_repeated() {
        assert_ne!(next_source_id(), next_source_id());
    }

    fn data(width: u32, height: u32) -> FrameData {
        FrameData {
            format: PixelFormat::Bgra,
            width,
            height,
            pixels: vec![9; (width * height * 4) as usize].into(),
            matrix: None,
            full_range: false,
        }
    }

    #[test]
    fn a_slot_numbers_frames_and_a_clear_and_ignores_what_cannot_be_drawn() {
        use crate::display::FrameSource;

        let slot = FrameSlot::new();

        assert_eq!(slot.version(), 0);
        assert!(slot.frame().is_none());
        assert!(!slot.push(data(0, 4)));
        assert_eq!(slot.version(), 0);

        assert!(slot.push(data(2, 2)));
        assert_eq!(slot.version(), 1);
        assert_eq!(slot.frame().unwrap().frame_id, 1);

        slot.clear();

        assert_eq!(slot.version(), 2);
        assert!(slot.frame().is_none());
    }

    #[test]
    fn a_matrix_in_the_data_wins_over_the_one_of_the_height() {
        use crate::display::FrameSource;

        let slot = FrameSlot::new();
        let mut frame = data(2, 2);

        frame.matrix = Some(YuvMatrix::Bt709);
        slot.push(frame);

        assert_eq!(slot.frame().unwrap().matrix, YuvMatrix::Bt709);

        slot.push(data(2, 2));

        assert_eq!(slot.frame().unwrap().matrix, YuvMatrix::Bt601);
    }

    #[test]
    fn frames_pushed_from_many_threads_never_share_a_number() {
        use crate::display::FrameSource;

        let slot = FrameSlot::new();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let slot = slot.clone();

                std::thread::spawn(move || {
                    for _ in 0..200 {
                        slot.push(data(2, 2));
                    }
                })
            })
            .collect();

        for thread in threads {
            thread.join().unwrap();
        }

        // 1600 pushes were numbered 1 to 1600, each once: none took the number of another.
        assert_eq!(slot.version(), 1600);
        assert_eq!(slot.frame().unwrap().frame_id, 1600);
    }

    #[test]
    fn a_waker_is_called_for_each_frame_until_it_is_dropped() {
        use crate::display::FrameSource;
        use std::sync::atomic::AtomicUsize;

        let slot = FrameSlot::new();
        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });

        slot.watch(&wake);
        slot.push(data(2, 2));
        slot.clear();

        assert_eq!(count.load(Ordering::SeqCst), 2);

        drop(wake);
        slot.push(data(2, 2));

        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
}
