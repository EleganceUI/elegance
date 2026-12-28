//! Video: frames of a picture that something else makes, and the views that show them.
//!
//! A source of frames is anything that is a [`FrameSource`]: it keeps the newest frame and says
//! when there is a new one, and the renderer draws it, again and again, without the UI thread
//! laying anything out. [`VideoFeed`] (made in `elg-media`) is the source for an app that has the
//! frames itself; [`VideoFeedView`] shows it. A camera, a player and a GPU image make their own sources and are
//! shown by the same element.

use crate::controls::button::{Button, PlainButtonStyle};
use crate::controls::slider::Slider;
use crate::environment::prop::{IntoProp, Prop};
use crate::ext::BasicView;
use crate::ext::{AccessibilityExt, LayoutExt, StyleExt, TextExt};
use crate::graphics::image::Image;
use crate::graphics::shapes::Capsule;
use crate::layout::Layout;
use crate::stacks::{HStack, ZStack};
use crate::text::Text;
use crate::text::font::{Font, Weight};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{CornerRadii, EdgeInsets, Point, ProposedSize, Rect, Size};
use elg_media::{Camera, GpuImage, GpuImageOrigin, VideoFeed, VideoPlayer};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Clip, Command, ContentMode, FrameSource, RectCommand, VideoCommand};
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
        list: &mut crate::graphics::paint::DisplayList,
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
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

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
        context.bind_as(
            id,
            "size",
            self.size.clone(),
            |element: &mut VideoElement, size| {
                element.natural = size;

                Change::Layout
            },
        );

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        if old
            .as_any()
            .and_then(|old| old.downcast_ref::<VideoNode>())
            .is_none()
        {
            return false;
        }

        let source = self.source.clone();
        let mode = self.mode;
        let mirrored = self.mirrored;
        let flipped = self.flipped;
        let owner = self.owner.clone();
        // Drop the replaced owner outside the tree borrow.
        let mut old_owner = None;

        let updated = context
            .tree()
            .update_kind::<VideoElement>(id, |element| {
                let changed = !Arc::ptr_eq(&element.source, &source)
                    || element.mode != mode
                    || element.mirrored != mirrored
                    || element.flipped != flipped;

                element.source = source;
                element.mode = mode;
                element.mirrored = mirrored;
                element.flipped = flipped;
                old_owner = std::mem::replace(&mut element._owner, owner);

                if changed { Change::Paint } else { Change::None }
            })
            .is_some();

        drop(old_owner);

        updated && context.rebind::<VideoElement, Size>(id, "size", self.size.clone())
    }
}

/// The frames of a [`VideoFeed`], on black, fitted to the view or filling it.
pub struct VideoFeedView {
    feed: VideoFeed,
    mode: ContentMode,
    mirrored: bool,
}

#[crate::dot_helpers]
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
    pub fn mode(mut self, mode: impl Into<ContentMode>) -> Self {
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

impl BasicView for VideoFeedView {}

/// The frames that a producer published to a [`GpuImage`], on black, fitted to the view or filling
/// it. A frame whose first row is at the bottom is shown the right way up.
pub struct GpuImageView {
    image: GpuImage,
    mode: ContentMode,
}

#[crate::dot_helpers]
impl GpuImageView {
    /// A view that fits the whole picture in itself.
    pub fn new(image: &GpuImage) -> Self {
        Self {
            image: image.clone(),
            mode: ContentMode::Fit,
        }
    }

    /// Fits the picture in the view or has it fill the view and be cut off.
    pub fn mode(mut self, mode: impl Into<ContentMode>) -> Self {
        self.mode = mode.into();

        self
    }
}

impl IntoView for GpuImageView {
    fn into_view(self) -> View {
        View::new(VideoNode {
            source: self.image.source(),
            size: self.image.size_state().into_prop(),
            mode: self.mode,
            mirrored: false,
            flipped: self.image.origin() == GpuImageOrigin::BottomLeft,
            owner: Some(Rc::new(self.image)),
        })
    }
}

impl BasicView for GpuImageView {}

/// A camera's picture, filling the view (cut off at it) or fitted into it, on black. It is a
/// mirror image where the camera was made mirrored. Without a proposed size it takes the size of
/// the frames, and 320 by 180 until there is one. The view keeps the camera alive.
pub struct CameraView {
    camera: Camera,
    mode: ContentMode,
}

#[crate::dot_helpers]
impl CameraView {
    /// A view of `camera` that fills itself.
    pub fn new(camera: &Camera) -> Self {
        Self {
            camera: camera.clone(),
            mode: ContentMode::Fill,
        }
    }

    /// Fills the view and is cut off at it, or fits the whole picture in it.
    pub fn mode(mut self, mode: impl Into<ContentMode>) -> Self {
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

impl BasicView for CameraView {}

/// A video's picture, fitted into the view or filling it, on black. Its ideal size is the video's
/// own, and 320 by 180 until it is known. The view keeps the player alive.
pub struct VideoView {
    player: VideoPlayer,
    mode: ContentMode,
}

#[crate::dot_helpers]
impl VideoView {
    /// A view that fits the whole picture in itself.
    pub fn new(player: &VideoPlayer) -> Self {
        Self {
            player: player.clone(),
            mode: ContentMode::Fit,
        }
    }

    /// Fits the picture in the view, or has it fill the view and be cut off.
    pub fn mode(mut self, mode: impl Into<ContentMode>) -> Self {
        self.mode = mode.into();

        self
    }
}

impl IntoView for VideoView {
    fn into_view(self) -> View {
        let feed = self.player.feed();

        View::new(VideoNode {
            source: feed.source(),
            size: feed.size_state().into_prop(),
            mode: self.mode,
            mirrored: false,
            flipped: false,
            owner: Some(Rc::new(self.player)),
        })
    }
}

impl BasicView for VideoView {}

/// The time as `m:ss`, or `h:mm:ss` from an hour, for a count of seconds that a media file gave and
/// that may be anything.
fn clock(seconds: f64) -> String {
    let whole = if seconds.is_finite() {
        seconds.clamp(0.0, f64::from(i32::MAX)) as i64
    } else {
        0
    };

    if whole >= 3600 {
        format!("{}:{:02}:{:02}", whole / 3600, whole / 60 % 60, whole % 60)
    } else {
        format!("{}:{:02}", whole / 60, whole % 60)
    }
}

/// Two icons with one showing: an image does not change, and its opacity can.
fn switch_icon(on: &str, off: &str, showing_on: impl Fn() -> bool + Clone + 'static) -> View {
    let for_off = showing_on.clone();

    ZStack::new()
        .child(Image::system(on).opacity(move || if showing_on() { 1.0 } else { 0.0 }))
        .child(Image::system(off).opacity(move || if for_off() { 0.0 } else { 1.0 }))
        .into_view()
        .frame(18, 18)
}

/// A button of an icon that does not look like a button.
fn icon_button(
    icon: View,
    label: impl Fn() -> String + 'static,
    action: impl FnMut() + 'static,
) -> View {
    Button::new(icon, action)
        .style(PlainButtonStyle)
        .accessibility_label(label)
}

/// Controls of a video: play and pause, a scrubber, the time, and mute. They go over the picture
/// or under it: white on a translucent black capsule, and the time reads "Can't play this video"
/// when the player has an error.
pub struct VideoControls {
    player: VideoPlayer,
}

impl VideoControls {
    pub fn new(player: &VideoPlayer) -> Self {
        Self {
            player: player.clone(),
        }
    }
}

impl IntoView for VideoControls {
    fn into_view(self) -> View {
        let player = self.player;
        let (for_play, for_label, for_action) = (player.clone(), player.clone(), player.clone());
        let play = icon_button(
            switch_icon("pause.fill", "play.fill", move || for_play.is_playing()),
            move || {
                String::from(if for_label.is_playing() {
                    "Pause"
                } else {
                    "Play"
                })
            },
            move || for_action.toggle(),
        );
        let (for_icon, for_label, for_action) = (player.clone(), player.clone(), player.clone());
        let mute = icon_button(
            switch_icon("speaker-slash.fill", "speaker-high.fill", move || {
                for_icon.is_muted()
            }),
            move || {
                String::from(if for_label.is_muted() {
                    "Unmute"
                } else {
                    "Mute"
                })
            },
            move || for_action.set_muted(!for_action.is_muted()),
        );
        let for_time = player.clone();
        let time = Text::new(move || {
            if for_time.error().is_empty() {
                format!(
                    "{} / {}",
                    clock(for_time.time()),
                    clock(for_time.duration())
                )
            } else {
                String::from("Can't play this video")
            }
        })
        .font(Font::platform(12.0, Weight::Regular))
        .into_view()
        .fixed_size_axes(true, true);
        let for_value = player.clone();
        let scrubber = Slider::new(player.progress_binding())
            .into_view()
            .accessibility_label("Position")
            .accessibility_value(move || {
                format!(
                    "{} of {}",
                    clock(for_value.time()),
                    clock(for_value.duration())
                )
            });

        HStack::new()
            .spacing(12)
            .child(play)
            .child(scrubber)
            .child(time)
            .child(mute)
            .into_view()
            .foreground_style(Color::WHITE)
            .padding_insets(EdgeInsets {
                top: 8.0,
                leading: 14.0,
                bottom: 8.0,
                trailing: 14.0,
            })
            .background_in(Color::BLACK.with_alpha(0.55), Capsule)
    }
}

impl BasicView for VideoControls {}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn the_time_is_minutes_and_seconds_and_hours_from_an_hour() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(59.9), "0:59");
        assert_eq!(clock(61.0), "1:01");
        assert_eq!(clock(3599.0), "59:59");
        assert_eq!(clock(3600.0), "1:00:00");
        assert_eq!(clock(3.0 * 3600.0 + 125.0), "3:02:05");
    }

    #[test]
    fn a_time_that_a_file_gave_wrongly_is_zero_or_the_nearest_that_makes_sense() {
        assert_eq!(clock(f64::NAN), "0:00");
        assert_eq!(clock(f64::INFINITY), "0:00");
        assert_eq!(clock(-5.0), "0:00");
        assert!(clock(1e30).starts_with("596523:"));
    }
}
