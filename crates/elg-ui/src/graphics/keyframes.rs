//! SwiftUI-style keyframe animations for views: [`KeyframeTrack`], [`LinearKeyframe`],
//! [`CubicKeyframe`], [`SpringKeyframe`], [`MoveKeyframe`], and [`KeyframeAnimatorExt`].

use crate::environment::prop::{IntoProp, Number, Prop};
use crate::graphics::paint::{
    DisplayList, append_faded, contains_scroll, draw_bounds, scaled, translate,
};
use crate::layout::Layout;
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::transition::AnimationValue;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::{
    KeyframePlayback, KeyframeProperty, KeyframeSegment, KeyframeTimeline, KeyframeValues,
    PropertyTrack, Spring, frame_time,
};
use elg_core::throw_usage;
use elg_geometry::{Point, ProposedSize, Rect, Size, Transform2D};
use elg_paint::{BlendMode, LayerTransform, UnitPoint};
use elg_reactive::effect;
use elg_render::display::{Command, Layer};
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

/// Marker `ViewNode` carrying a single [`KeyframeSegment`] for `elg!` blocks inside
/// [`KeyframeTrack`].
struct KeyframeSegmentNode(KeyframeSegment<f32>);

impl ViewNode for KeyframeSegmentNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, _context: &LowerContext) -> ElementId {
        throw_usage("Keyframe entries must be placed inside a KeyframeTrack");
    }
}

/// Marker `ViewNode` carrying a [`PropertyTrack`] for `elg!` blocks inside [`KeyframeTimeline`].
struct KeyframeTrackNode(PropertyTrack);

impl ViewNode for KeyframeTrackNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, _context: &LowerContext) -> ElementId {
        throw_usage("KeyframeTrack must be placed inside a KeyframeTimeline");
    }
}

/// Extracts [`PropertyTrack`]s built as [`KeyframeTrack`] views inside `elg! { KeyframeTimeline { ... } }`.
pub fn keyframe_tracks_from_views(views: impl IntoIterator<Item = View>) -> Vec<PropertyTrack> {
    let mut tracks = Vec::new();

    for view in views {
        if let Some(node) = view.downcast_node::<KeyframeTrackNode>() {
            tracks.push(node.0.clone());
        } else {
            throw_usage("KeyframeTimeline children must be KeyframeTrack entries");
        }
    }

    tracks
}

/// A linear keyframe moving to `target` over `duration` seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearKeyframe {
    target: f32,
    duration: f64,
}

#[crate::dot_helpers]
impl LinearKeyframe {
    /// Creates a linear keyframe moving to `target` over `duration` seconds.
    pub fn new(target: impl Number, duration: impl Number) -> Self {
        Self {
            target: target.to_f32(),
            duration: f64::from(duration.to_f32()),
        }
    }

    /// Sets the duration in seconds (for `LinearKeyframe(target, duration: 0.2)` in `elg!`).
    pub fn duration(mut self, seconds: impl Number) -> Self {
        self.duration = f64::from(seconds.to_f32());

        self
    }
}

impl From<LinearKeyframe> for KeyframeSegment<f32> {
    fn from(value: LinearKeyframe) -> Self {
        Self::Linear {
            target: value.target,
            duration: value.duration,
        }
    }
}

impl IntoView for LinearKeyframe {
    fn into_view(self) -> View {
        View::new(KeyframeSegmentNode(self.into()))
    }
}

/// A smooth cubic-spline keyframe moving to `target` over `duration` seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicKeyframe {
    target: f32,
    duration: f64,
}

#[crate::dot_helpers]
impl CubicKeyframe {
    /// Creates a cubic keyframe moving to `target` over `duration` seconds.
    pub fn new(target: impl Number, duration: impl Number) -> Self {
        Self {
            target: target.to_f32(),
            duration: f64::from(duration.to_f32()),
        }
    }

    /// Sets the duration in seconds (for `CubicKeyframe(target, duration: 0.3)` in `elg!`).
    pub fn duration(mut self, seconds: impl Number) -> Self {
        self.duration = f64::from(seconds.to_f32());

        self
    }
}

impl From<CubicKeyframe> for KeyframeSegment<f32> {
    fn from(value: CubicKeyframe) -> Self {
        Self::Cubic {
            target: value.target,
            duration: value.duration,
        }
    }
}

impl IntoView for CubicKeyframe {
    fn into_view(self) -> View {
        View::new(KeyframeSegmentNode(self.into()))
    }
}

/// A spring-driven keyframe moving toward `target` over `duration` seconds with velocity
/// continuity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringKeyframe {
    target: f32,
    duration: f64,
    spring: Spring,
}

#[crate::dot_helpers]
impl SpringKeyframe {
    /// Creates a spring keyframe moving toward `target` over `duration` seconds with
    /// [`Spring::smooth()`].
    pub fn new(target: impl Number, duration: impl Number) -> Self {
        Self {
            target: target.to_f32(),
            duration: f64::from(duration.to_f32()),
            spring: Spring::smooth(),
        }
    }

    /// Sets the duration in seconds (for `SpringKeyframe(target, duration: 0.4, spring: .bouncy)`).
    pub fn duration(mut self, seconds: impl Number) -> Self {
        self.duration = f64::from(seconds.to_f32());

        self
    }

    /// Sets the spring parameters (for example `.smooth`, `.snappy`, or `.bouncy` in `elg!`).
    pub fn spring(mut self, spring: impl Into<Spring>) -> Self {
        self.spring = spring.into();

        self
    }
}

impl From<SpringKeyframe> for KeyframeSegment<f32> {
    fn from(value: SpringKeyframe) -> Self {
        Self::Spring {
            target: value.target,
            duration: value.duration,
            spring: value.spring,
        }
    }
}

impl IntoView for SpringKeyframe {
    fn into_view(self) -> View {
        View::new(KeyframeSegmentNode(self.into()))
    }
}

/// An instant zero-duration jump to `target`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveKeyframe {
    target: f32,
}

impl MoveKeyframe {
    /// Creates an instant jump to `target`.
    pub fn new(target: impl Number) -> Self {
        Self {
            target: target.to_f32(),
        }
    }
}

impl From<MoveKeyframe> for KeyframeSegment<f32> {
    fn from(value: MoveKeyframe) -> Self {
        Self::Move {
            target: value.target,
        }
    }
}

impl IntoView for MoveKeyframe {
    fn into_view(self) -> View {
        View::new(KeyframeSegmentNode(self.into()))
    }
}

/// Builder for a single property track inside a [`KeyframeTimeline`], usable in both plain Rust
/// and `elg!`:
///
/// ```ignore
/// KeyframeTrack(.offset_y) {
///     LinearKeyframe(0, duration: 0.1)
///     SpringKeyframe(-24, duration: 0.35, spring: .bouncy)
///     SpringKeyframe(0, duration: 0.4, spring: .smooth)
/// }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframeTrack {
    track: PropertyTrack,
}

#[crate::dot_helpers]
impl KeyframeTrack {
    /// Starts a track animating `property`.
    pub fn new(property: impl Into<KeyframeProperty>) -> Self {
        Self {
            track: PropertyTrack::new(property.into()),
        }
    }

    /// Sets an explicit initial value at `t = 0`, overriding the property's neutral default.
    pub fn initial(mut self, value: impl Number) -> Self {
        self.track = self.track.initial(value.to_f32());

        self
    }

    /// Appends a single keyframe segment.
    pub fn segment(mut self, segment: impl Into<KeyframeSegment<f32>>) -> Self {
        self.track = self.track.push(segment.into());

        self
    }

    /// Appends keyframes built as views inside an `elg!` block.
    pub fn keyframes(mut self, views: impl IntoIterator<Item = View>) -> Self {
        for view in views {
            if let Some(node) = view.downcast_node::<KeyframeSegmentNode>() {
                self.track = self.track.push(node.0.clone());
            } else {
                throw_usage(
                    "KeyframeTrack children must be LinearKeyframe, CubicKeyframe, SpringKeyframe, or MoveKeyframe",
                );
            }
        }

        self
    }

    /// Unwraps the underlying [`PropertyTrack`].
    pub fn into_track(self) -> PropertyTrack {
        self.track
    }
}

impl From<KeyframeTrack> for PropertyTrack {
    fn from(value: KeyframeTrack) -> Self {
        value.track
    }
}

impl IntoView for KeyframeTrack {
    fn into_view(self) -> View {
        View::new(KeyframeTrackNode(self.track))
    }
}

/// Playback and anchor options for [`KeyframeAnimatorExt`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct KeyframeAnimatorOptions {
    pub playback: KeyframePlayback,
    pub anchor: UnitPoint,
}

#[crate::dot_helpers]
impl KeyframeAnimatorOptions {
    /// Plays forever when `true`, or once when `false`.
    pub fn repeating(mut self, repeating: bool) -> Self {
        self.playback.plays = if repeating { -1 } else { 1 };

        self
    }

    /// Plays `count` times (at least once).
    pub fn repeat_count(mut self, count: i32) -> Self {
        self.playback.plays = count.max(1);

        self
    }

    /// Runs backwards on every second play when `true`.
    pub fn autoreverses(mut self, autoreverses: bool) -> Self {
        self.playback.autoreverses = autoreverses;

        self
    }

    /// Waits `seconds` before playback begins.
    pub fn delay(mut self, seconds: impl Number) -> Self {
        let s = f64::from(seconds.to_f32());

        self.playback.delay = if s.is_finite() { s.max(0.0) } else { 0.0 };

        self
    }

    /// Anchor point for scale, rotation, and skew (defaults to [`UnitPoint::CENTER`]).
    pub fn anchor(mut self, anchor: impl Into<UnitPoint>) -> Self {
        self.anchor = anchor.into();

        self
    }
}

enum TriggerMode {
    AutoPlay,
    OnChange(Rc<dyn Fn() -> Box<dyn FnMut() -> bool>>),
    WhileActive(Prop<bool>),
}

struct KeyframeAnimatorElement {
    timeline: KeyframeTimeline,
    playback: KeyframePlayback,
    anchor: UnitPoint,
    /// Start timestamp on the frame clock, or `None` when idle / inactive.
    start: Option<f64>,
    active: bool,
}

impl KeyframeAnimatorElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    fn current_sample(&self) -> (KeyframeValues, bool) {
        let Some(started) = self.start else {
            return (KeyframeValues::default(), false);
        };
        let elapsed = (frame_time() - started).max(0.0);

        self.timeline.sample_playback(elapsed, self.playback)
    }

    fn apply_values(
        &self,
        values: KeyframeValues,
        mut commands: Vec<Command>,
        frame: Rect,
        list: &mut DisplayList,
    ) {
        if values.offset_x != 0.0 || values.offset_y != 0.0 {
            translate(&mut commands, values.offset_x, values.offset_y);
        }

        let opacity = if values.opacity.is_nan() {
            1.0
        } else {
            values.opacity.clamp(0.0, 1.0)
        };

        if opacity <= 0.0 || commands.is_empty() {
            return;
        }

        let blur = if values.blur.is_finite() {
            values.blur.max(0.0)
        } else {
            0.0
        };
        let has_transform = values.rotation != 0.0
            || values.scale_x != 1.0
            || values.scale_y != 1.0
            || values.skew_x != 0.0
            || values.skew_y != 0.0;
        let mut transform: Option<LayerTransform> = None;

        if has_transform {
            if values.scale_x == 0.0 || values.scale_y == 0.0 {
                return;
            }

            let pivot = Point::new(
                frame.x + values.offset_x + self.anchor.x * frame.width,
                frame.y + values.offset_y + self.anchor.y * frame.height,
            );
            let uniform_scale_only = values.rotation == 0.0
                && values.skew_x == 0.0
                && values.skew_y == 0.0
                && values.scale_x == values.scale_y
                && values.scale_x > 0.0;

            if uniform_scale_only && !contains_scroll(&commands) {
                scaled(&mut commands, values.scale_x, pivot);
            } else {
                let mut matrix = Transform2D::scale(values.scale_x, values.scale_y);

                if values.skew_x != 0.0 || values.skew_y != 0.0 {
                    matrix = matrix.skewed(values.skew_x, values.skew_y);
                }

                if values.rotation != 0.0 {
                    matrix = matrix.rotated(values.rotation);
                }

                if !matrix.is_finite() || matrix.determinant().abs() <= 1e-12 {
                    return;
                }

                transform = Some(LayerTransform::from_transform(matrix, pivot));
            }
        }

        let needs_layer = blur > 0.0 || transform.is_some();

        if !needs_layer {
            append_faded(list, commands, opacity);

            return;
        }

        let Some(bounds) = draw_bounds(&commands) else {
            return;
        };

        list.commands.push(Command::Layer(Box::new(Layer {
            bounds,
            opacity,
            shadow: None,
            inner_shadow: None,
            blur,
            blur_opaque: false,
            color_matrix: None,
            blend: BlendMode::Normal,
            transform,
            mask: None,
            children: commands,
        })));
    }
}

impl ElementKind for KeyframeAnimatorElement {
    fn name(&self) -> &'static str {
        "KeyframeAnimator"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        let (values, animating) = self.current_sample();

        out.property("tracks", self.timeline.all_tracks().len());
        out.property("duration", format!("{:.2}s", self.timeline.duration()));

        if animating {
            out.badges.animating = true;
        }

        if values.offset_x != 0.0 || values.offset_y != 0.0 {
            out.metrics.offset = Some(Point::new(values.offset_x, values.offset_y));
        }

        if values.rotation != 0.0 {
            out.metrics.rotation_deg = Some(values.rotation);
        }

        if values.scale_x != 1.0 || values.scale_y != 1.0 {
            out.metrics.scale = Some((values.scale_x, values.scale_y));
        }

        if values.opacity != 1.0 {
            out.metrics.opacity = Some(values.opacity);
        }
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::content(layout, id).map_or(Size::default(), |content| {
            layout.size_that_fits(content, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = Self::content(layout, id) {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn grid_cell(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> crate::stacks::grid_view::GridCell {
        Self::content(layout, id).map_or_else(Default::default, |content| layout.grid_cell(content))
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| layout.layout_priority(content))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::content(layout, id).is_some_and(|content| layout.is_spacer(content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| layout.z_index(content))
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let Some(content) = Self::content(layout, id) else {
            return;
        };

        let frame = layout.frame_of(id);
        let mut inner = list.scratch();

        layout.paint(content, &mut inner);
        inner.draw_rings();
        list.absorb(&inner);

        let (values, animating) = self.current_sample();

        self.apply_values(values, inner.commands, frame, list);
        list.animating |= animating;
    }

    fn content_offset(&self) -> Point {
        let (values, _) = self.current_sample();

        Point::new(values.offset_x, values.offset_y)
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let offset = self.content_offset();
        let point = Point::new(point.x - offset.x, point.y - offset.y);

        Self::content(layout, id).is_some_and(|content| layout.hit_test(content, point, path))
    }
}

struct KeyframeAnimatorNode {
    content: View,
    timeline: KeyframeTimeline,
    options: KeyframeAnimatorOptions,
    mode: TriggerMode,
}

impl ViewNode for KeyframeAnimatorNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let initial_start = match &self.mode {
            TriggerMode::AutoPlay => Some(frame_time()),
            TriggerMode::OnChange(_) | TriggerMode::WhileActive(_) => None,
        };
        let id = context.tree().insert(KeyframeAnimatorElement {
            timeline: self.timeline.clone(),
            playback: self.options.playback,
            anchor: self.options.anchor,
            start: initial_start,
            active: matches!(self.mode, TriggerMode::AutoPlay),
        });

        match &self.mode {
            TriggerMode::AutoPlay => {}
            TriggerMode::OnChange(make_watcher) => {
                let mut watcher = make_watcher();
                let tree = context.tree().downgrade();

                effect(move || {
                    if watcher()
                        && let Some(tree) = tree.upgrade()
                    {
                        tree.with_kind_mut(id, |element: &mut KeyframeAnimatorElement| {
                            element.start = Some(frame_time());
                            element.active = true;
                        });
                        tree.invalidate_paint(id);
                    }
                });
            }
            TriggerMode::WhileActive(active_prop) => {
                let initialized = Rc::new(Cell::new(false));
                let init_flag = initialized.clone();

                context.bind(
                    id,
                    active_prop.clone(),
                    move |element: &mut KeyframeAnimatorElement, active| {
                        let first = !init_flag.replace(true);

                        if !first && element.active == active {
                            return Change::None;
                        }

                        element.active = active;
                        element.start = active.then(frame_time);

                        Change::Paint
                    },
                );
            }
        }

        let content = self.content.lower(context);

        context.tree().attach(id, content);

        id
    }
}

/// View modifiers that drive parallel keyframe tracks on the frame clock.
#[crate::dot_helpers]
pub trait KeyframeAnimatorExt: IntoView + Sized {
    /// Plays `timeline` once on mount. Pass `repeating: true`, `autoreverses: true`, `delay: ...`,
    /// or `anchor: ...` in `elg!`, or use [`keyframe_animator_with`](Self::keyframe_animator_with).
    fn keyframe_animator(self, timeline: KeyframeTimeline) -> View {
        self.keyframe_animator_with(timeline, |options| options)
    }

    /// Plays `timeline` on mount with custom [`KeyframeAnimatorOptions`].
    fn keyframe_animator_with(
        self,
        timeline: KeyframeTimeline,
        options: impl FnOnce(KeyframeAnimatorOptions) -> KeyframeAnimatorOptions,
    ) -> View {
        View::new(KeyframeAnimatorNode {
            content: self.into_view(),
            timeline,
            options: options(KeyframeAnimatorOptions::default()),
            mode: TriggerMode::AutoPlay,
        })
    }

    /// Replays `timeline` from the start whenever `trigger` changes.
    fn keyframe_animator_on(
        self,
        timeline: KeyframeTimeline,
        trigger: impl AnimationValue + Clone,
    ) -> View {
        self.keyframe_animator_on_with(timeline, trigger, |options| options)
    }

    /// Replays `timeline` from the start whenever `trigger` changes, with custom options.
    fn keyframe_animator_on_with(
        self,
        timeline: KeyframeTimeline,
        trigger: impl AnimationValue + Clone,
        options: impl FnOnce(KeyframeAnimatorOptions) -> KeyframeAnimatorOptions,
    ) -> View {
        View::new(KeyframeAnimatorNode {
            content: self.into_view(),
            timeline,
            options: options(KeyframeAnimatorOptions::default()),
            mode: TriggerMode::OnChange(Rc::new(move || trigger.clone().into_watcher())),
        })
    }

    /// Plays `timeline` while `active` is `true` and resets to neutral when `false`.
    fn keyframe_animator_when(
        self,
        timeline: KeyframeTimeline,
        active: impl IntoProp<bool>,
    ) -> View {
        self.keyframe_animator_when_with(timeline, active, |options| options)
    }

    /// Plays `timeline` while `active` is `true` with custom options.
    fn keyframe_animator_when_with(
        self,
        timeline: KeyframeTimeline,
        active: impl IntoProp<bool>,
        options: impl FnOnce(KeyframeAnimatorOptions) -> KeyframeAnimatorOptions,
    ) -> View {
        View::new(KeyframeAnimatorNode {
            content: self.into_view(),
            timeline,
            options: options(KeyframeAnimatorOptions::default()),
            mode: TriggerMode::WhileActive(active.into_prop()),
        })
    }
}

impl<V: IntoView> KeyframeAnimatorExt for V {}
