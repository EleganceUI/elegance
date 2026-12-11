//! Video: frames of a picture that something else makes, and the views that show them.
//!
//! A source of frames is anything that is a [`FrameSource`]: it keeps the newest frame and says
//! when there is a new one, and the renderer draws it, again and again, without the UI thread
//! laying anything out. [`VideoFeed`] (made in `elg-media`) is the source for an app that has the
//! frames itself; [`VideoFeedView`] shows it. A camera, a player and a GPU image make their own sources and are
//! shown by the same element.

use crate::layout::Layout;
use crate::prop::{IntoProp, Prop};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_display::{Clip, Command, ContentMode, FrameSource, RectCommand, VideoCommand};
use elg_geometry::{CornerRadii, Point, ProposedSize, Rect, Size};
use elg_media::{Camera, VideoFeed};
use elg_paint::{Color, ShapeStyle};
use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

/// The size a video view has until it knows how big its pictures are.
const UNKNOWN_SIZE: Size = Size {
    width: 320.0,
    height: 180.0,
};

/// The element of a video: black, and the picture in it.
struct VideoElement {
    source: Arc<dyn FrameSource>,
    mode: ContentMode,
    mirrored: bool,
    flipped: bool,
    /// The size of the picture in pixels, zero while it is not known.
    natural: Size,
    /// What makes the frames and their size (a feed, a player), kept for as long as the view is
    /// there, so that its state is not ended while the view still reads it.
    _owner: Option<Rc<dyn Any>>,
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
    /// What the source and the size belong to, which the view keeps alive.
    pub owner: Option<Rc<dyn Any>>,
}

impl ViewNode for VideoNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(VideoElement {
            source: self.source.clone(),
            mode: self.mode,
            mirrored: self.mirrored,
            flipped: self.flipped,
            natural: Size::default(),
            _owner: self.owner.clone(),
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
    pub fn content_mode(mut self, mode: impl Into<ContentMode>) -> Self {
        self.mode = mode.into();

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
            size: self.feed.size_state().into_prop(),
            mode: self.mode,
            mirrored: self.mirrored,
            flipped: false,
            owner: Some(Rc::new(self.feed)),
        })
    }
}

/// A camera's picture, filling the view (cut off at it) or fitted into it, on black. It is a
/// mirror image where the camera was made mirrored. Without a proposed size it takes the size of
/// the frames, and 320 by 180 until there is one. The view keeps the camera alive.
pub struct CameraView {
    camera: Camera,
    mode: ContentMode,
}

impl CameraView {
    /// A view of `camera` that fills itself.
    pub fn new(camera: &Camera) -> Self {
        Self {
            camera: camera.clone(),
            mode: ContentMode::Fill,
        }
    }

    /// Fills the view and is cut off at it, or fits the whole picture in it.
    pub fn content_mode(mut self, mode: impl Into<ContentMode>) -> Self {
        self.mode = mode.into();

        self
    }
}

impl IntoView for CameraView {
    fn into_view(self) -> View {
        let feed = self.camera.feed();

        View::new(VideoNode {
            source: feed.source(),
            size: feed.size_state().into_prop(),
            mode: self.mode,
            mirrored: self.camera.mirrored(),
            flipped: false,
            owner: Some(Rc::new(self.camera)),
        })
    }
}
