//! Frames that an app, a camera or a player pushes, and the handle that the UI thread reads.

use crate::remote::{CoalescedRemote, Remote};
use elg_geometry::Size;
use elg_reactive::State;
use elg_render::display::{FrameData, FrameSlot, FrameSource, PixelFormat};
use std::sync::{Arc, Mutex};

/// Frames pushed by the app, from any thread: what a video view shows.
///
/// Make it on the UI thread. It is the handle that reads the size of the picture as state; the
/// frames are pushed with a [`FeedSender`], which goes to other threads.
#[derive(Clone)]
pub struct VideoFeed {
    ui: std::rc::Rc<FeedUi>,
}

struct FeedUi {
    slot: Arc<FrameSlot>,
    size: Remote<Size>,
    has_frame: Remote<bool>,
    sender: FeedSender,
}

impl VideoFeed {
    pub fn new() -> Self {
        let slot = FrameSlot::new();
        let size = Remote::new(Size::default());
        let has_frame = Remote::new(false);
        let sender = FeedSender {
            slot: slot.clone(),
            publish_lock: Arc::new(Mutex::new(())),
            size: CoalescedRemote::new(Size::default(), size.setter()),
            has_frame: CoalescedRemote::new(false, has_frame.setter()),
        };

        Self {
            ui: std::rc::Rc::new(FeedUi {
                slot,
                size,
                has_frame,
                sender,
            }),
        }
    }

    /// What pushes frames, which can go to any thread.
    pub fn sender(&self) -> FeedSender {
        self.ui.sender.clone()
    }

    /// The size in pixels of the picture, zero before the first frame and after `clear`. A read that
    /// effects and computed values depend on.
    pub fn size(&self) -> Size {
        self.ui.size.get()
    }

    /// Whether there is a frame. A read that effects and computed values depend on.
    pub fn has_frame(&self) -> bool {
        self.ui.has_frame.get()
    }

    /// The same as [`FeedSender::push`], from the UI thread.
    pub fn push(
        &self,
        format: PixelFormat,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        full_range: bool,
    ) {
        self.ui
            .sender
            .push(format, width, height, pixels, full_range);
    }

    /// The same as [`FeedSender::clear`], from the UI thread.
    pub fn clear(&self) {
        self.ui.sender.clear();
    }

    /// What a view draws from.
    pub fn source(&self) -> Arc<dyn FrameSource> {
        self.ui.slot.clone()
    }

    /// The size of the picture, as the state a view binds to.
    pub fn size_state(&self) -> State<Size> {
        self.ui.size.state()
    }
}

impl Default for VideoFeed {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for VideoFeed {
    fn eq(&self, other: &Self) -> bool {
        self.ui.slot.id() == other.ui.slot.id()
    }
}

impl std::fmt::Debug for VideoFeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.ui.slot.fmt(f)
    }
}

/// Pushes frames to a [`VideoFeed`] from any thread.
#[derive(Clone, Debug)]
pub struct FeedSender {
    slot: Arc<FrameSlot>,
    /// Serializes slot publication with UI metadata updates so concurrent senders never leave
    /// mismatched size and frame state.
    publish_lock: Arc<Mutex<()>>,
    size: CoalescedRemote<Size>,
    has_frame: CoalescedRemote<bool>,
}

impl FeedSender {
    /// Shows a picture of `width` by `height` pixels. Rows are packed, with no padding, the top
    /// first. A frame that has no area, or fewer bytes than its format takes, is ignored. YUV
    /// pictures take BT.709 from 720 rows up and BT.601 below; with `full_range` luma and chroma
    /// use all 256 values and not 16 to 235 and 16 to 240.
    pub fn push(
        &self,
        format: PixelFormat,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        full_range: bool,
    ) {
        self.push_data(FrameData {
            format,
            width,
            height,
            pixels: pixels.into(),
            matrix: None,
            full_range,
        });
    }

    /// Shows a frame that says what its matrix is, and whose bytes may be shared with others.
    pub fn push_data(&self, data: FrameData) {
        let size = Size::new(data.width as f32, data.height as f32);
        let _guard = self.publish_lock.lock().unwrap_or_else(|e| e.into_inner());

        if self.slot.push(data) {
            self.size.set(size);
            self.has_frame.set(true);
        }
    }

    /// Shows nothing but black until the next frame.
    pub fn clear(&self) {
        let _guard = self.publish_lock.lock().unwrap_or_else(|e| e.into_inner());

        self.slot.clear();
        self.size.set(Size::default());
        self.has_frame.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_core::ui_tasks::run_ui_tasks;

    fn bgra(width: u32, height: u32) -> Vec<u8> {
        vec![7; (width * height * 4) as usize]
    }

    #[test]
    fn frames_of_one_size_tell_the_ui_thread_once_and_a_new_size_or_a_clear_tells_it_again() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let feed = VideoFeed::new();
        let sender = feed.sender();

        // Nothing is waiting from earlier.
        run_ui_tasks();

        sender.push(PixelFormat::Bgra, 4, 2, bgra(4, 2), false);

        assert!(run_ui_tasks());
        assert_eq!(feed.size(), Size::new(4.0, 2.0));
        assert!(feed.has_frame());

        // The sixtieth frame of a second says nothing new, and the UI thread is not woken for it.
        sender.push(PixelFormat::Bgra, 4, 2, bgra(4, 2), false);
        sender.push(PixelFormat::Bgra, 4, 2, bgra(4, 2), false);

        assert!(!run_ui_tasks());

        sender.push(PixelFormat::Bgra, 8, 2, bgra(8, 2), false);

        assert!(run_ui_tasks());
        assert_eq!(feed.size(), Size::new(8.0, 2.0));

        feed.clear();
        feed.clear();

        assert!(run_ui_tasks());
        assert_eq!(feed.size(), Size::default());
        assert!(!feed.has_frame());

        // Rapid size changes before the UI thread drains coalesce into the latest size.
        sender.push(PixelFormat::Bgra, 2, 2, bgra(2, 2), false);
        sender.push(PixelFormat::Bgra, 6, 4, bgra(6, 4), false);
        sender.push(PixelFormat::Bgra, 10, 8, bgra(10, 8), false);

        assert!(run_ui_tasks());
        assert_eq!(feed.size(), Size::new(10.0, 8.0));
        assert!(feed.has_frame());
        assert!(!run_ui_tasks());
    }

    #[test]
    fn a_frame_that_cannot_be_drawn_tells_the_ui_thread_nothing() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let feed = VideoFeed::new();

        run_ui_tasks();
        feed.push(PixelFormat::Bgra, 4, 2, vec![0; 3], false);

        assert!(!run_ui_tasks());
        assert!(!feed.has_frame());
    }
}
