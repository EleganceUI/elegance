//! Frames of video: what a renderer is given to draw, and the snapshot it takes of each source for
//! one frame.

use crate::{Command, Scene};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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
}

/// One frame of video held in memory.
#[derive(Debug, Clone)]
pub struct VideoFrame {
    /// The source it came from, as [`FrameSource::id`](crate::FrameSource::id) names it.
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
}

impl VideoFrame {
    /// The bytes a frame of this format and size holds.
    pub fn packed_size(format: PixelFormat, width: u32, height: u32) -> usize {
        let (w, h) = (width as usize, height as usize);
        let chroma = w.div_ceil(2) * h.div_ceil(2);

        match format {
            PixelFormat::Bgra => w * h * 4,
            PixelFormat::Yuy2 => w * h * 2,
            PixelFormat::Nv12 | PixelFormat::I420 => w * h + 2 * chroma,
        }
    }

    /// Whether the frame can be drawn: it has an area, enough bytes, and the width its format
    /// needs.
    pub fn is_drawable(&self) -> bool {
        let even = self.format != PixelFormat::Yuy2 || self.width.is_multiple_of(2);

        self.width > 0
            && self.height > 0
            && even
            && self.pixels.len() >= Self::packed_size(self.format, self.width, self.height)
    }
}

static NEXT_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

/// A number no other source of this process has had, for [`FrameSource::id`](crate::FrameSource::id).
pub fn next_source_id() -> u64 {
    NEXT_SOURCE_ID.fetch_add(1, Ordering::Relaxed)
}

/// The sources a scene draws, each once, wherever they are in it.
pub fn sources_of(scene: &Scene) -> Vec<Arc<dyn crate::FrameSource>> {
    fn walk(commands: &[Command], found: &mut Vec<Arc<dyn crate::FrameSource>>) {
        for command in commands {
            match command {
                Command::Video(video) => {
                    if !found.iter().any(|source| source.id() == video.source.id()) {
                        found.push(video.source.clone());
                    }
                }
                Command::Clip(clip) => walk(&clip.children, found),
                Command::Scroll(scroll) => walk(&scroll.children, found),
                Command::Layer(layer) => {
                    walk(&layer.children, found);

                    if let Some(mask) = &layer.mask {
                        walk(mask, found);
                    }
                }
                _ => {}
            }
        }
    }

    let mut found = Vec::new();

    walk(&scene.commands, &mut found);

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

        frames.take(&scene.commands);

        frames
    }

    fn take(&mut self, commands: &[Command]) {
        for command in commands {
            match command {
                Command::Video(video) => {
                    let source = &video.source;

                    self.frames
                        .entry(source.id())
                        .or_insert_with(|| source.frame());
                }
                Command::Clip(clip) => self.take(&clip.children),
                Command::Scroll(scroll) => self.take(&scroll.children),
                Command::Layer(layer) => {
                    self.take(&layer.children);

                    if let Some(mask) = &layer.mask {
                        self.take(mask);
                    }
                }
                _ => {}
            }
        }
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
    fn source_ids_are_never_repeated() {
        assert_ne!(next_source_id(), next_source_id());
    }
}
