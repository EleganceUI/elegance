//! Video: frames of a picture that something else makes, and the views that show them.
//!
//! A source of frames is anything that is a [`FrameSource`]: it keeps the newest frame and says
//! when there is a new one, and the renderer draws it, again and again, without the UI thread
//! laying anything out. [`VideoFeed`] is the source for an app that has the frames itself;
//! [`VideoFeedView`] shows it. A camera, a player and a GPU image make their own sources and are
//! shown by the same element.

use crate::layout::Layout;
use crate::prop::{IntoProp, Prop};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::ui_tasks::post_ui_task;
use elg_display::{
    Clip, Command, ContentMode, FrameSource, PixelFormat, RectCommand, VideoCommand, VideoFrame,
    YuvMatrix, next_source_id,
};
use elg_geometry::{CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{State, without_scope};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// The size a video view has until it knows how big its pictures are.
const UNKNOWN_SIZE: Size = Size {
    width: 320.0,
    height: 180.0,
};

type Waker = Weak<dyn Fn() + Send + Sync>;

/// What a feed keeps, for any thread.
struct FeedShared {
    id: u64,
    frame: Mutex<Option<VideoFrame>>,
    /// The number of the newest frame, 0 when there is none.
    version: AtomicU64,
    /// What to call when there is a new frame. Dropped when whoever asked has gone.
    wakers: Mutex<Vec<Waker>>,
}

impl FeedShared {
    fn wake(&self) {
        let mut wakers = self.wakers.lock().expect("the wakers of a feed");

        wakers.retain(|waker| match waker.upgrade() {
            Some(wake) => {
                wake();

                true
            }
            None => false,
        });
    }
}

impl std::fmt::Debug for FeedShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoFeed").field("id", &self.id).finish()
    }
}

impl FrameSource for FeedShared {
    fn id(&self) -> u64 {
        self.id
    }

    fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn frame(&self) -> Option<VideoFrame> {
        self.frame.lock().expect("the frame of a feed").clone()
    }

    fn watch(&self, wake: &Arc<dyn Fn() + Send + Sync>) {
        self.wakers
            .lock()
            .expect("the wakers of a feed")
            .push(Arc::downgrade(wake));
    }
}

/// The size of the picture of a feed and whether it has one, as the UI thread reads them.
type FeedStates = (State<Size>, State<bool>);

thread_local! {
    /// The reactive state of the feeds of the UI thread, by feed, which the tasks that frames
    /// post reach. A state cannot go to another thread, and so it is looked for here.
    static FEED_STATES: RefCell<HashMap<u64, FeedStates>> = RefCell::default();
}

/// Frames pushed by the app, from any thread: what a [`VideoFeedView`] shows.
///
/// Make it on the UI thread. It is the handle that reads the size of the picture as state; the
/// frames are pushed with a [`FeedSender`], which goes to other threads.
#[derive(Clone)]
pub struct VideoFeed {
    ui: std::rc::Rc<FeedUi>,
}

struct FeedUi {
    shared: Arc<FeedShared>,
    size: State<Size>,
    has_frame: State<bool>,
}

impl Drop for FeedUi {
    fn drop(&mut self) {
        FEED_STATES.with(|states| states.borrow_mut().remove(&self.shared.id));

        self.size.dispose();
        self.has_frame.dispose();
    }
}

// The states are those of the UI thread and are only read there: a feed is kept by what runs on
// it, and what the other threads have is a `FeedSender`.
impl VideoFeed {
    pub fn new() -> Self {
        let shared = Arc::new(FeedShared {
            id: next_source_id(),
            frame: Mutex::new(None),
            version: AtomicU64::new(0),
            wakers: Mutex::new(Vec::new()),
        });
        let (size, has_frame) = without_scope(|| (State::new(Size::default()), State::new(false)));

        FEED_STATES.with(|states| {
            states.borrow_mut().insert(shared.id, (size, has_frame));
        });

        Self {
            ui: std::rc::Rc::new(FeedUi {
                shared,
                size,
                has_frame,
            }),
        }
    }

    /// What pushes frames, which can go to any thread.
    pub fn sender(&self) -> FeedSender {
        FeedSender {
            shared: self.ui.shared.clone(),
        }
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
        self.sender()
            .push(format, width, height, pixels, full_range);
    }

    /// The same as [`FeedSender::clear`], from the UI thread.
    pub fn clear(&self) {
        self.sender().clear();
    }

    fn source(&self) -> Arc<dyn FrameSource> {
        self.ui.shared.clone()
    }

    fn size_prop(&self) -> Prop<Size> {
        self.ui.size.into_prop()
    }
}

impl Default for VideoFeed {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for VideoFeed {
    fn eq(&self, other: &Self) -> bool {
        self.ui.shared.id == other.ui.shared.id
    }
}

impl std::fmt::Debug for VideoFeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.ui.shared.fmt(f)
    }
}

/// Pushes frames to a [`VideoFeed`] from any thread.
#[derive(Clone, Debug)]
pub struct FeedSender {
    shared: Arc<FeedShared>,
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
        let version = self.shared.version.load(Ordering::Acquire) + 1;
        let frame = VideoFrame {
            source: self.shared.id,
            frame_id: version,
            width,
            height,
            format,
            matrix: YuvMatrix::for_height(height),
            full_range,
            pixels: pixels.into(),
        };

        if !frame.is_drawable() {
            return;
        }

        let size = Size::new(width as f32, height as f32);

        *self.shared.frame.lock().expect("the frame of a feed") = Some(frame);
        self.shared.version.store(version, Ordering::Release);
        self.shared.wake();
        self.tell_ui(size, true);
    }

    /// Shows nothing but black until the next frame.
    pub fn clear(&self) {
        *self.shared.frame.lock().expect("the frame of a feed") = None;
        // A number that was not a frame's before, so that what drew the last one draws again.
        self.shared.version.fetch_add(1, Ordering::AcqRel);
        self.shared.wake();
        self.tell_ui(Size::default(), false);
    }

    /// Updates the states that the UI thread reads, there.
    fn tell_ui(&self, size: Size, has_frame: bool) {
        let id = self.shared.id;

        post_ui_task(move || {
            FEED_STATES.with(|states| {
                if let Some((size_state, has_state)) = states.borrow().get(&id) {
                    size_state.set(size);
                    has_state.set(has_frame);
                }
            });
        });
    }
}

/// The element of a video: black, and the picture in it.
struct VideoElement {
    source: Arc<dyn FrameSource>,
    mode: ContentMode,
    mirrored: bool,
    flipped: bool,
    /// The size of the picture in pixels, zero while it is not known.
    natural: Size,
}

impl ElementKind for VideoElement {
    fn name(&self) -> &'static str {
        "VideoView"
    }

    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        info.role = crate::accessibility::AccessRole::Video;
    }

    /// The size of the picture, or 320 by 180 until it is known, where nothing is proposed.
    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        let natural = if self.natural.width > 0.0 && self.natural.height > 0.0 {
            self.natural
        } else {
            UNKNOWN_SIZE
        };

        proposal.replacing_unspecified(natural)
    }

    fn paint(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        list: &mut crate::paint::DisplayList,
    ) {
        let frame = layout.frame_of(id);

        list.commands.push(Command::Rect(RectCommand {
            rect: frame,
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(Color::BLACK),
            border: Color::CLEAR,
            border_width: 0.0,
        }));

        // Where the picture is turned over, the rectangle of the picture is read backwards.
        let (x, width) = if self.mirrored {
            (1.0, -1.0)
        } else {
            (0.0, 1.0)
        };
        let (y, height) = if self.flipped {
            (1.0, -1.0)
        } else {
            (0.0, 1.0)
        };
        let video = Command::Video(VideoCommand {
            rect: frame,
            uv: Rect::new(x, y, width, height),
            source: self.source.clone(),
            frame_version: self.source.version(),
            opacity: 1.0,
            content_mode: Some(self.mode),
        });

        // A picture that fills its frame is cut off at it.
        if self.mode == ContentMode::Fill {
            list.commands.push(Command::Clip(Clip {
                rect: frame,
                radii: CornerRadii::default(),
                children: vec![video],
            }));
        } else {
            list.commands.push(video);
        }
    }

    /// Opaque over its whole frame, so that what is done on it reaches the handlers around it.
    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        _: &mut Vec<ElementId>,
    ) -> bool {
        crate::events::contains(layout.frame_of(id), point)
    }
}

/// A view of a source of frames. Cameras and GPU images are shown with it too.
pub(crate) struct VideoNode {
    pub source: Arc<dyn FrameSource>,
    pub size: Prop<Size>,
    pub mode: ContentMode,
    pub mirrored: bool,
    pub flipped: bool,
}

impl ViewNode for VideoNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(VideoElement {
            source: self.source.clone(),
            mode: self.mode,
            mirrored: self.mirrored,
            flipped: self.flipped,
            natural: Size::default(),
        });

        // The size of the picture is known once there is one, and the view is laid out again.
        context.bind(id, self.size.clone(), |element: &mut VideoElement, size| {
            element.natural = size;

            Change::Layout
        });

        id
    }
}

/// The frames of a [`VideoFeed`], on black, fitted to the view or filling it.
pub struct VideoFeedView {
    feed: VideoFeed,
    mode: ContentMode,
    mirrored: bool,
}

impl VideoFeedView {
    /// A view that fits the whole picture in itself.
    pub fn new(feed: &VideoFeed) -> Self {
        Self {
            feed: feed.clone(),
            mode: ContentMode::Fit,
            mirrored: false,
        }
    }

    /// Fits the picture in the view or has it fill the view and be cut off.
    pub fn content_mode(mut self, mode: ContentMode) -> Self {
        self.mode = mode;

        self
    }

    /// Shows the picture the other way round, left to right.
    pub fn mirrored(mut self, mirrored: bool) -> Self {
        self.mirrored = mirrored;

        self
    }
}

impl IntoView for VideoFeedView {
    fn into_view(self) -> View {
        View::new(VideoNode {
            source: self.feed.source(),
            size: self.feed.size_prop(),
            mode: self.mode,
            mirrored: self.mirrored,
            flipped: false,
        })
    }
}
