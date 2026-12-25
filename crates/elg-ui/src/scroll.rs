//! The scroll view: content that is larger than the room it has, shown through it and moved by the
//! wheel, the keys, the scroll bars, and what takes focus.

use crate::environment::prop::{IntoProp, Prop};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::target::{EventBinding, HandlerRef};
use crate::events::{
    EventHandler, EventResult, HoverDelay, KeyEvent, KeyKind, PointerEvent, PointerKind,
    ScrollEvent, contains,
};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::styles::theme::ThemeColor;
use crate::tree::{Change, ElementId, ElementKind, WeakTreeRef};
use crate::view::foreach::{IntoItemKey, ItemKey};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::{Animated, Animation};
use elg_geometry::{Axis, CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{GesturePhase, Key, PointerButton};
use elg_reactive::{DeferEffects, State, without_scope};
use elg_render::display::{Command, RectCommand, Scroll};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// What an arrow key scrolls.
const LINE: f32 = 40.0;
/// How much room is left around what is scrolled into sight.
const REVEAL_MARGIN: f32 = 8.0;
/// The space between a scroll bar and the edge.
const BAR_INSET: f32 = 2.0;
const BAR_THICKNESS: f32 = 6.0;
const MIN_THUMB: f32 = 24.0;
/// Extra room to grab a thumb in.
const THUMB_GRAB_SLOP: f32 = 4.0;
/// How opaque a scroll bar is when it shows fully.
const INDICATOR_ALPHA: f32 = 0.55;

/// Which ways a scroll view scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollAxes {
    Vertical,
    Horizontal,
    Both,
}

impl ScrollAxes {
    fn scrolls(self, axis: Axis) -> bool {
        matches!(
            (self, axis),
            (Self::Both, _)
                | (Self::Vertical, Axis::Vertical)
                | (Self::Horizontal, Axis::Horizontal)
        )
    }
}

/// What a scroll position was asked to do.
#[derive(Debug, Clone, PartialEq)]
enum Request {
    Top {
        animated: bool,
    },
    End {
        animated: bool,
    },
    Offset {
        offset: Point,
        animated: bool,
    },
    /// The item of a lazy list with this key to the top, aimed at again for a few layouts, as the
    /// sizes of the items above it become known.
    Item {
        key: ItemKey,
        settle: u32,
    },
}

/// What a lazy list asks of the scroll view around it.
pub(crate) trait ScrollInfo {
    /// What shows of the content, in the space that the content is laid out in.
    fn visible_rect(&self) -> Rect;

    /// Has the list `id` laid out again whenever what shows changes.
    fn watch(&self, id: ElementId);

    /// Stops watching `id` when the lazy list unmounts.
    fn unwatch(&self, id: ElementId);

    /// Moves what shows by `delta` along `axis`, so that a view whose items above it changed size
    /// stays where it is. Returns whether it did.
    fn anchor_shift(&self, axis: Axis, delta: f32) -> bool;
}

/// The scroll view that the views below are in, for the lazy lists among them.
pub(crate) struct ScrollInfoKey;

impl EnvironmentKey for ScrollInfoKey {
    type Value = Option<Rc<dyn ScrollInfo>>;

    const NAME: &'static str = "elg.scroll_info";

    fn default_value(_: &EnvironmentValues) -> Self::Value {
        None
    }
}

impl ScrollInfo for RefCell<ScrollState> {
    /// What shows where the view is heading, so that what it glides over is made too.
    fn visible_rect(&self) -> Rect {
        let state = self.borrow();

        Rect::new(
            state.viewport.x + state.target.x,
            state.viewport.y + state.target.y,
            state.viewport.width,
            state.viewport.height,
        )
    }

    fn watch(&self, id: ElementId) {
        let mut state = self.borrow_mut();

        if !state.lists.contains(&id) {
            state.lists.push(id);
        }
    }

    fn unwatch(&self, id: ElementId) {
        self.borrow_mut().lists.retain(|list| *list != id);
    }

    fn anchor_shift(&self, axis: Axis, delta: f32) -> bool {
        let mut state = self.borrow_mut();
        let current = if axis == Axis::Vertical {
            state.target.y
        } else {
            state.target.x
        };

        // At the start, items put before the first one come into view and do not push it down.
        if !state.scrolls(axis) || current <= 0.5 {
            return false;
        }

        if axis == Axis::Vertical {
            // Following the end instead.
            if state.sticks_to_end && state.pinned {
                return false;
            }

            state.target.y += delta;
            state.offset_y.shift(delta);
        } else {
            state.target.x += delta;
            state.offset_x.shift(delta);
        }

        state.tell_offset();

        true
    }
}

/// Scrolls a scroll view from code, and says where it is: make one, give it to the scroll view, and call
/// it from event handlers. Copies are of the same scroll view.
#[derive(Clone, Default)]
pub struct ScrollPosition {
    target: Rc<RefCell<Target>>,
}

struct Target {
    state: Option<Weak<RefCell<ScrollState>>>,
    request: Option<Request>,
    /// Where the scroll view is heading, for what reads it.
    offset: State<Point>,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            state: None,
            request: None,
            // It lasts as long as the position, which a scope need not own.
            offset: without_scope(|| State::new(Point::default())),
        }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        self.offset.dispose();
    }
}

impl ScrollPosition {
    pub fn new() -> Self {
        Self::default()
    }

    /// Scrolls to the top, keeping the horizontal offset. It is done in the next layout of the scroll
    /// view; before it is built, in its first.
    pub fn scroll_to_top(&self, animated: bool) {
        self.ask(Request::Top { animated });
    }

    /// Scrolls the item of a lazy list inside it, which has this key, to the top, without gliding.
    /// Nothing happens if no list inside has the key.
    pub fn scroll_to(&self, key: impl IntoItemKey) {
        self.ask(Request::Item {
            key: key.into_item_key(),
            settle: 4,
        });
    }

    /// Scrolls to the end, keeping the horizontal offset.
    pub fn scroll_to_end(&self, animated: bool) {
        self.ask(Request::End { animated });
    }

    /// Scrolls so that `offset` of the content, in points from its top left corner, is at the top left of
    /// the view, or as near to that as it scrolls. What a lazy list above it has not made yet is as long as
    /// the list estimates: to come back to a row of one, use [`scroll_to`](Self::scroll_to).
    pub fn scroll_to_offset(&self, offset: Point, animated: bool) {
        self.ask(Request::Offset { offset, animated });
    }

    /// How far the scroll view is scrolled, in points; while it glides, where it will come to rest. Reading
    /// it depends on it. It is zero until the scroll view is laid out, and stays as it was once that is gone.
    pub fn offset(&self) -> Point {
        let offset = self.target.borrow().offset;

        offset.get()
    }

    fn ask(&self, request: Request) {
        let state = {
            let mut target = self.target.borrow_mut();

            target.request = Some(request);
            target.state.as_ref().and_then(Weak::upgrade)
        };

        // The view that asks to be laid out again, if it is there.
        if let Some(state) = state {
            let (tree, id) = {
                let state = state.borrow();

                (state.tree.as_ref().and_then(WeakTreeRef::upgrade), state.id)
            };

            if let (Some(tree), Some(id)) = (tree, id) {
                tree.invalidate_layout(id);
            }
        }
    }
}

/// Content that is shown through a window of its own, which is all the room that the scroll view is
/// offered: the content has its ideal size along the axes that scroll, and what is offered across.
/// The wheel, a touch pad, the keys that the view in focus does not take (the arrows, Page Up and Down,
/// Home and End), dragging the scroll bars, and Tab to a view that is out of sight scroll it.
pub struct ScrollView {
    content: View,
    axes: ScrollAxes,
    shows_indicators: Prop<bool>,
    sticks_to_end: Prop<bool>,
    position: Option<ScrollPosition>,
}

#[crate::dot_helpers]
impl ScrollView {
    /// A scroll view that scrolls up and down.
    pub fn new(content: impl IntoView) -> Self {
        Self {
            content: content.into_view(),
            axes: ScrollAxes::Vertical,
            shows_indicators: Prop::Value(true),
            sticks_to_end: Prop::Value(false),
            position: None,
        }
    }

    /// What it scrolls, instead of what it was made with.
    pub fn content(mut self, content: impl IntoView) -> Self {
        self.content = content.into_view();

        self
    }

    pub fn axes(mut self, axes: impl Into<ScrollAxes>) -> Self {
        let axes = axes.into();

        self.axes = axes;

        self
    }

    /// Whether scroll bars show, while it scrolls or the pointer is over it; they do by default.
    pub fn shows_indicators(mut self, shows: impl IntoProp<bool>) -> Self {
        self.shows_indicators = shows.into_prop();

        self
    }

    /// For logs: it starts at the end, and while it is scrolled to the end it stays there as the
    /// content grows, without animating. Scrolled back, it stays where it is.
    pub fn sticks_to_end(mut self, sticks: impl IntoProp<bool>) -> Self {
        self.sticks_to_end = sticks.into_prop();

        self
    }

    /// A position to scroll it from code with.
    pub fn position(mut self, position: ScrollPosition) -> Self {
        self.position = Some(position);

        self
    }
}

impl IntoView for ScrollView {
    fn into_view(self) -> View {
        View::new(self)
    }
}

/// What is known of a scroll view where its handler and its element both need it.
struct ScrollState {
    axes: ScrollAxes,
    shows_indicators: bool,
    sticks_to_end: bool,
    /// Where it was laid out, and the size of the content then.
    viewport: Rect,
    content_size: Size,
    /// Where the offset is heading.
    target: Point,
    offset_x: Animated<f32>,
    offset_y: Animated<f32>,
    /// How opaque the scroll bars are.
    indicators: Animated<f32>,
    /// It is scrolled to the end, so that a view that sticks to it goes with it.
    pinned: bool,
    hovered: bool,
    /// The scroll bar being dragged, and where the press was and the offset then.
    dragging: Option<Axis>,
    drag_start: Point,
    drag_offset: Point,
    id: Option<ElementId>,
    tree: Option<WeakTreeRef>,
    position: Option<ScrollPosition>,
    environment: EnvironmentValues,
    /// The lazy lists inside, which make their rows by what shows.
    lists: Vec<ElementId>,
}

/// The scroll bar of an axis: where it is, and how far the thumb can move.
struct Thumb {
    rect: Rect,
    travel: f32,
}

impl ScrollState {
    fn scrolls(&self, axis: Axis) -> bool {
        self.axes.scrolls(axis)
    }

    /// How far the content can be scrolled along each axis.
    fn max_offset(&self) -> Point {
        Point::new(
            if self.scrolls(Axis::Horizontal) {
                (self.content_size.width - self.viewport.width).max(0.0)
            } else {
                0.0
            },
            if self.scrolls(Axis::Vertical) {
                (self.content_size.height - self.viewport.height).max(0.0)
            } else {
                0.0
            },
        )
    }

    /// Where the offset is now, within the range.
    fn offset(&self) -> Point {
        let max = self.max_offset();

        Point::new(
            self.offset_x.current().clamp(0.0, max.x),
            self.offset_y.current().clamp(0.0, max.y),
        )
    }

    fn asks_for_frames(&self) -> bool {
        self.offset_x.animating() || self.offset_y.animating() || self.indicators.animating()
    }

    /// Scrolls to `target`, within the range, gliding there if there is an animation. Returns whether
    /// it moved.
    fn scroll_to(&mut self, target: Point, animation: Option<&Animation>) -> bool {
        let max = self.max_offset();
        let clamp = |value: f32, max: f32| {
            if value.is_nan() {
                0.0
            } else {
                value.clamp(0.0, max)
            }
        };
        let target = Point::new(clamp(target.x, max.x), clamp(target.y, max.y));

        if target == self.target {
            return false;
        }

        self.target = target;
        self.offset_x.set(target.x, animation);
        self.offset_y.set(target.y, animation);
        // At the end: it follows the end as the content grows.
        self.pinned = target.y >= max.y - 0.5;
        self.tell_offset();

        true
    }

    /// Tells what reads the offset of the scroll position where the view is heading. The effects of it wait,
    /// as this is called while the state of the view is borrowed.
    fn tell_offset(&self) {
        if let Some(position) = &self.position {
            let offset = position.target.borrow().offset;
            let _later = DeferEffects::new();

            offset.set(self.target);
        }
    }

    fn show_indicators(&mut self) {
        self.indicators.set(1.0, None);
    }

    /// Fades the scroll bars out after a pause, unless the pointer is on the view or a bar is held.
    fn fade_indicators(&mut self) {
        if self.hovered || self.dragging.is_some() {
            return;
        }

        let fade = Animation::ease_out(0.4).delay(0.8);

        self.indicators.set(0.0, Some(&fade));
    }

    fn thumb(&self, axis: Axis, viewport: Rect) -> Option<Thumb> {
        let vertical = axis == Axis::Vertical;
        let (view, content) = if vertical {
            (viewport.height, self.content_size.height)
        } else {
            (viewport.width, self.content_size.width)
        };

        if !self.shows_indicators || !self.scrolls(axis) || content <= view + 0.5 {
            return None;
        }

        // The corner is left free when both bars show.
        let other = axis == Axis::Horizontal && self.thumb(Axis::Vertical, viewport).is_some();
        let track = view
            - 2.0 * BAR_INSET
            - if other {
                BAR_THICKNESS + BAR_INSET
            } else {
                0.0
            };

        if !track.is_finite() || track <= 0.0 {
            return None;
        }

        let full = (track * view / content)
            .max(MIN_THUMB.min(track))
            .min(track);
        let travel = track - full;
        let max = if vertical {
            self.max_offset().y
        } else {
            self.max_offset().x
        };
        let offset = if vertical {
            self.offset_y.current()
        } else {
            self.offset_x.current()
        }
        .clamp(0.0, max);
        let position = if max > 0.0 {
            offset / max * travel
        } else {
            0.0
        };
        let rect = if vertical {
            Rect::new(
                viewport.max_x() - BAR_INSET - BAR_THICKNESS,
                viewport.y + BAR_INSET + position,
                BAR_THICKNESS,
                full,
            )
        } else {
            Rect::new(
                viewport.x + BAR_INSET + position,
                viewport.max_y() - BAR_INSET - BAR_THICKNESS,
                full,
                BAR_THICKNESS,
            )
        };

        Some(Thumb { rect, travel })
    }

    /// The scroll bar a point is on, if the bars show.
    fn thumb_at(&self, point: Point, viewport: Rect) -> Option<Axis> {
        // Bars that are hidden do not take clicks from the content.
        if !self.hovered && self.indicators.current() < 0.05 {
            return None;
        }

        [Axis::Vertical, Axis::Horizontal].into_iter().find(|axis| {
            self.thumb(*axis, viewport)
                .is_some_and(|thumb| contains(thumb.rect.inset(-THUMB_GRAB_SLOP), point))
        })
    }

    /// Does what a scroll position was asked, now that sizes are known.
    fn apply_request(&mut self) {
        let Some(position) = self.position.clone() else {
            return;
        };
        let mut target = position.target.borrow_mut();

        // An item is asked of the lists in the arrangement, which has the layout.
        if matches!(target.request, Some(Request::Item { .. })) {
            return;
        }

        let Some(request) = target.request.take() else {
            return;
        };

        drop(target);

        let animation = Animation::smooth(0.45);
        let how = |animated: bool| animated.then_some(&animation);
        let max = self.max_offset();

        match request {
            Request::Top { animated } => {
                self.scroll_to(Point::new(self.target.x, 0.0), how(animated));
            }
            Request::End { animated } => {
                self.scroll_to(Point::new(self.target.x, max.y), how(animated));
            }
            Request::Offset { offset, animated } => {
                self.scroll_to(offset, how(animated));
            }
            // Done where the lists inside can be asked.
            Request::Item { .. } => {}
        }

        self.show_indicators();
        self.fade_indicators();
    }

    /// Scrolls the least that brings `rect`, which is in the scroll view's own space as drawn, into
    /// sight with a margin, or to its start where it is longer than the view.
    fn reveal(&mut self, rect: Rect) -> bool {
        let offset = self.offset();
        let fit = |start: f32, length: f32, view: f32, current: f32| {
            let start = start - REVEAL_MARGIN;
            let length = length + 2.0 * REVEAL_MARGIN;

            if start < current || length > view {
                start
            } else if start + length > current + view {
                start + length - view
            } else {
                current
            }
        };
        let mut target = self.target;

        if self.scrolls(Axis::Vertical) {
            target.y = fit(
                rect.y - self.viewport.y + offset.y,
                rect.height,
                self.viewport.height,
                self.target.y,
            );
        }

        if self.scrolls(Axis::Horizontal) {
            target.x = fit(
                rect.x - self.viewport.x + offset.x,
                rect.width,
                self.viewport.width,
                self.target.x,
            );
        }

        let animation = Animation::ease_out(0.25);
        let moved = self.scroll_to(target, Some(&animation));

        if moved {
            self.show_indicators();
            self.fade_indicators();
        }

        moved
    }
}

type Shared = Rc<RefCell<ScrollState>>;

// TODO(update): update in place (`ViewNode::update`): update the content, keeping where it is scrolled to. Until then
// it is made again where its view changes.
impl ViewNode for ScrollView {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let state: Shared = Rc::new(RefCell::new(ScrollState {
            axes: self.axes,
            shows_indicators: true,
            sticks_to_end: false,
            viewport: Rect::default(),
            content_size: Size::default(),
            target: Point::default(),
            offset_x: Animated::new(0.0),
            offset_y: Animated::new(0.0),
            indicators: Animated::new(0.0),
            pinned: true,
            hovered: false,
            dragging: None,
            drag_start: Point::default(),
            drag_offset: Point::default(),
            id: None,
            tree: Some(context.tree().downgrade()),
            position: self.position.clone(),
            environment: context.environment().clone(),
            lists: Vec::new(),
        }));

        if let Some(position) = &self.position {
            position.target.borrow_mut().state = Some(Rc::downgrade(&state));
        }

        let handler: HandlerRef = Rc::new(RefCell::new(ScrollHandler {
            state: state.clone(),
        }));
        let id = context.tree().insert(ScrollElement {
            state: state.clone(),
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: true,
                environment: context.environment().clone(),
            },
        });

        state.borrow_mut().id = Some(id);

        context.bind(
            id,
            self.shows_indicators.clone(),
            |element: &mut ScrollElement, shows| {
                element.state.borrow_mut().shows_indicators = shows;

                Change::Paint
            },
        );

        context.bind(
            id,
            self.sticks_to_end.clone(),
            |element: &mut ScrollElement, sticks| {
                let mut state = element.state.borrow_mut();

                if state.sticks_to_end == sticks {
                    return Change::None;
                }

                state.sticks_to_end = sticks;

                Change::Layout
            },
        );

        // The lists inside that make their items as they scroll into sight ask this view what shows.
        let mut inside = context.environment().clone();
        let info: Rc<dyn ScrollInfo> = state;

        inside.set::<ScrollInfoKey>(Some(info));

        let content = self
            .content
            .lower(&context.with_environment(inside).with_spacer_axis(None));

        context.tree().attach(id, content);

        id
    }
}

/// The list inside `from` that has the item `key`, and where the item is along it.
fn find_item(
    layout: &mut Layout<'_>,
    from: ElementId,
    key: &ItemKey,
) -> Option<(ElementId, Axis, f32)> {
    if let Some((axis, offset)) = layout.item_offset(from, key) {
        return Some((from, axis, offset));
    }

    layout
        .children(from)
        .into_iter()
        .find_map(|child| find_item(layout, child, key))
}

struct ScrollElement {
    state: Shared,
    binding: EventBinding,
}

impl ScrollElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for ScrollElement {
    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        info.role = crate::accessibility::AccessRole::ScrollView;
    }

    fn name(&self) -> &'static str {
        "ScrollView"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        let state = self.state.borrow();
        let offset = state.offset();

        out.badges.scroll = true;
        out.badges.clip = true;
        out.property("offset", format!("{:.0}, {:.0}", offset.x, offset.y));
        out.property(
            "viewport",
            format!("{:.0} × {:.0}", state.viewport.width, state.viewport.height),
        );
        out.property(
            "content",
            format!(
                "{:.0} × {:.0}",
                state.content_size.width, state.content_size.height
            ),
        );
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    /// The content is laid out in place, and drawn and hit moved by the offset.
    fn content_offset(&self) -> Point {
        let offset = self.state.borrow().offset();

        Point::new(-offset.x, -offset.y)
    }

    fn scrolls_content(&self) -> bool {
        true
    }

    fn clips_hit_testing(&self) -> bool {
        true
    }

    fn clips_drawing(&self) -> bool {
        true
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let Some(content) = Self::content(layout, id) else {
            return Size::default();
        };
        let ideal = layout.size_that_fits(content, self.content_proposal(proposal));

        // It takes all it is offered; where nothing is, it is as big as its content.
        Size::new(
            proposal
                .width
                .filter(|w| w.is_finite())
                .unwrap_or(ideal.width),
            proposal
                .height
                .filter(|h| h.is_finite())
                .unwrap_or(ideal.height),
        )
    }

    fn arrange(&mut self, layout: &mut Layout<'_>, id: ElementId, bounds: Rect, _: ProposedSize) {
        let Some(content) = Self::content(layout, id) else {
            return;
        };
        let inner = self.content_proposal(ProposedSize {
            width: Some(bounds.width),
            height: Some(bounds.height),
        });
        let size = layout.size_that_fits(content, inner);

        let (resized, before_target) = {
            let mut state = self.state.borrow_mut();
            let resized =
                state.viewport.width != bounds.width || state.viewport.height != bounds.height;
            let before_target = state.target;

            state.viewport = bounds;
            state.content_size = size;

            (resized, before_target)
        };

        {
            let mut state = self.state.borrow_mut();

            let max = state.max_offset();

            // Staying in range when the content or the view changed size.
            if state.target.x > max.x || state.target.y > max.y {
                let target = Point::new(state.target.x.min(max.x), state.target.y.min(max.y));

                state.target = target;
                state.offset_x.set(target.x, None);
                state.offset_y.set(target.y, None);
            }

            // Following the end, which moved: go with it.
            if state.sticks_to_end
                && state.pinned
                && state.scrolls(Axis::Vertical)
                && state.target.y != max.y
            {
                state.target.y = max.y;
                state.offset_y.set(max.y, None);
            }

            state.apply_request();
        }

        self.aim_at_item(layout, content, bounds);
        self.state.borrow().tell_offset();

        // The lists inside decide which rows to make by what shows: invalidate them before placing
        // `content` whenever the viewport size OR programmatic scroll target changed, because
        // `Layout::place` would otherwise skip unchanged `content` bounds/proposal.
        let lists = {
            let state = self.state.borrow();

            if resized || state.target != before_target {
                state.lists.clone()
            } else {
                Vec::new()
            }
        };

        for list in lists {
            layout.invalidate_layout(list);
        }

        // Along the axes that scroll the content starts at the corner; across them it is centred.
        let state = self.state.borrow();
        let x = if state.scrolls(Axis::Horizontal) {
            bounds.x
        } else {
            bounds.x + (bounds.width - size.width) / 2.0
        };
        let y = if state.scrolls(Axis::Vertical) {
            bounds.y
        } else {
            bounds.y + (bounds.height - size.height) / 2.0
        };

        drop(state);

        layout.place(content, Point::new(x, y), inner);
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let Some(content) = Self::content(layout, id) else {
            return;
        };
        let viewport = layout.frame_of(id);
        let mut inner = list.scratch();

        layout.paint(content, &mut inner);
        list.absorb(&inner);

        let state = self.state.borrow();
        let offset = state.offset();
        let scale = if list.scale > 0.0 { list.scale } else { 1.0 };
        let whole = |value: f32| (value * scale).round() / scale;
        let offset = Point::new(whole(offset.x), whole(offset.y));

        list.hold_rings_of(&mut inner, viewport, Point::new(-offset.x, -offset.y));

        // The content is where it was laid out, and the renderer moves it by the offset, on whole
        // pixels of the window.
        list.commands.push(Command::Scroll(Scroll {
            id: id.number() + 1,
            viewport,
            offset,
            children: inner.commands,
        }));

        if state.asks_for_frames() {
            list.animating = true;
        }

        let visibility = state.indicators.current().clamp(0.0, 1.0);

        if visibility <= 0.0 {
            return;
        }

        let mut color = state.environment.color(ThemeColor::Secondary);

        color.a *= INDICATOR_ALPHA * visibility;

        for axis in [Axis::Vertical, Axis::Horizontal] {
            if let Some(thumb) = state.thumb(axis, viewport) {
                list.commands.push(Command::Rect(RectCommand {
                    rect: thumb.rect,
                    radii: CornerRadii::all(BAR_THICKNESS / 2.0),
                    fill: ShapeStyle::Color(color),
                    border: Color::CLEAR,
                    border_width: 0.0,
                }));
            }
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let frame = layout.frame_of(id);

        if !contains(frame, point) {
            // Clipped.
            return false;
        }

        let (on_bar, offset) = {
            let state = self.state.borrow();

            (state.thumb_at(point, frame).is_some(), state.offset())
        };

        if !on_bar && let Some(content) = Self::content(layout, id) {
            // The content is drawn moved by the offset, and so is hit there.
            layout.hit_test(
                content,
                Point::new(point.x + offset.x, point.y + offset.y),
                path,
            );
        }

        // The empty space inside still scrolls.
        true
    }

    fn reveal(&mut self, rect: Rect) -> bool {
        self.state.borrow_mut().reveal(rect)
    }

    fn lists(&self) -> Vec<ElementId> {
        self.state.borrow().lists.clone()
    }
}

impl ScrollElement {
    /// Scrolls to the item of a lazy list inside that a scroll position was asked for, and asks again
    /// for a few layouts, as the sizes of the items above it become real and it moves.
    fn aim_at_item(&self, layout: &mut Layout<'_>, content: ElementId, bounds: Rect) {
        let asked = {
            let state = self.state.borrow();

            state
                .position
                .as_ref()
                .and_then(|position| match &position.target.borrow().request {
                    Some(Request::Item { key, settle }) => Some((key.clone(), *settle)),
                    _ => None,
                })
        };

        let Some((key, settle)) = asked else {
            return;
        };

        let found = find_item(layout, content, &key);
        let mut state = self.state.borrow_mut();

        if let Some((stack, axis, offset)) = found {
            let frame = layout.target_of(stack);
            let mut target = state.target;

            // Along the axis that the list lays out along.
            if axis == Axis::Vertical {
                target.y = frame.y - bounds.y + offset;
            } else {
                target.x = frame.x - bounds.x + offset;
            }

            state.scroll_to(target, None);
            state.show_indicators();
            state.fade_indicators();
        }

        if let Some(position) = &state.position {
            let mut target = position.target.borrow_mut();

            if found.is_none() || settle <= 1 {
                target.request = None;
            } else {
                target.request = Some(Request::Item {
                    key,
                    settle: settle - 1,
                });
            }
        }
    }

    /// The content has its ideal size along the axes that scroll, and the size offered across them.
    fn content_proposal(&self, proposal: ProposedSize) -> ProposedSize {
        let state = self.state.borrow();

        ProposedSize {
            width: if state.scrolls(Axis::Horizontal) {
                None
            } else {
                proposal.width
            },
            height: if state.scrolls(Axis::Vertical) {
                None
            } else {
                proposal.height
            },
        }
    }
}

struct ScrollHandler {
    state: Shared,
}

impl ScrollHandler {
    /// Repaints the scroll view without invalidating lazy lists inside it (for indicator fades).
    fn repaint(&self) {
        let (tree, id) = {
            let state = self.state.borrow();

            (state.tree.as_ref().and_then(WeakTreeRef::upgrade), state.id)
        };

        if let (Some(tree), Some(id)) = (tree, id) {
            tree.invalidate_paint(id);
        }
    }

    /// Another frame is wanted, as what is shown moved.
    fn moved(&self) {
        let (tree, id) = {
            let state = self.state.borrow();

            (state.tree.as_ref().and_then(WeakTreeRef::upgrade), state.id)
        };

        if let (Some(tree), Some(id)) = (tree, id) {
            tree.invalidate_paint(id);

            // What shows changed, and the lists inside make their rows by it.
            let lists = {
                let mut state = self.state.borrow_mut();
                state.lists.retain(|list| tree.contains(*list));
                state.lists.clone()
            };

            for list in lists {
                tree.invalidate_layout(list);
            }
        }
    }

    fn wheel(&self, event: &ScrollEvent) -> EventResult {
        let mut dx = event.dx;
        let mut dy = event.dy;
        let mut state = self.state.borrow_mut();

        // The notches of a wheel scroll a view that scrolls only sideways, which it only gets when a
        // gesture starts over it. A touch pad scrolls sideways by itself.
        if state.axes == ScrollAxes::Horizontal && dx == 0.0 && !event.precise {
            std::mem::swap(&mut dx, &mut dy);
        }

        let dx = if state.scrolls(Axis::Horizontal) {
            dx
        } else {
            0.0
        };
        let dy = if state.scrolls(Axis::Vertical) {
            dy
        } else {
            0.0
        };

        if dx == 0.0 && dy == 0.0 {
            return EventResult::NONE;
        }

        let animation = Animation::ease_out(0.16);
        let target = Point::new(state.target.x + dx, state.target.y + dy);
        let moved = state.scroll_to(target, (!event.precise).then_some(&animation));

        // At the end, an outer scroll view may take it.
        if !moved {
            return EventResult::NONE;
        }

        state.show_indicators();
        state.fade_indicators();

        EventResult {
            consumed: true,
            redraw: true,
            cancellable: false,
        }
    }
}

impl EventHandler for ScrollHandler {
    fn scroll(&mut self, event: &ScrollEvent, _: Rect) -> EventResult {
        // A touch pad's gesture follows its fingers, and the coasting that the system adds is not
        // taken: a view glides on its own.
        if event.momentum {
            return EventResult::NONE;
        }

        let result = match event.phase {
            GesturePhase::None
            | GesturePhase::Began
            | GesturePhase::Changed
            | GesturePhase::Ended
            | GesturePhase::Cancelled => self.wheel(event),
        };

        if result.redraw {
            self.moved();
        }

        result
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        {
            let mut state = self.state.borrow_mut();

            state.hovered = inside;

            if inside {
                let appear = Animation::ease_out(0.15);

                state.indicators.set(1.0, Some(&appear));
            } else {
                state.fade_indicators();
            }
        }

        self.repaint();

        EventResult::NONE
    }

    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay::default())
    }

    fn pointer(&mut self, event: &PointerEvent, bounds: Rect) -> EventResult {
        let result = {
            let mut state = self.state.borrow_mut();

            match event.kind {
                PointerKind::Down if event.button == PointerButton::Left => {
                    state.dragging = state.thumb_at(event.location, bounds);

                    if state.dragging.is_none() {
                        return EventResult::NONE;
                    }

                    state.drag_start = event.location;
                    state.drag_offset = state.target;
                    state.show_indicators();

                    EventResult {
                        consumed: true,
                        redraw: true,
                        cancellable: false,
                    }
                }
                PointerKind::Move => {
                    let Some(axis) = state.dragging else {
                        return EventResult::NONE;
                    };

                    let Some(thumb) = state.thumb(axis, bounds).filter(|thumb| thumb.travel > 0.0)
                    else {
                        return EventResult::consumed();
                    };

                    // The thumb follows the pointer: its travel is the whole range.
                    let max = state.max_offset();
                    let mut target = state.drag_offset;

                    if axis == Axis::Vertical {
                        target.y += (event.location.y - state.drag_start.y) * max.y / thumb.travel;
                    } else {
                        target.x += (event.location.x - state.drag_start.x) * max.x / thumb.travel;
                    }

                    state.scroll_to(target, None);

                    EventResult {
                        consumed: true,
                        redraw: true,
                        cancellable: false,
                    }
                }
                PointerKind::Up if event.button != PointerButton::Left => {
                    return EventResult::NONE;
                }
                PointerKind::Up | PointerKind::Cancel => {
                    if state.dragging.take().is_none() {
                        return EventResult::NONE;
                    }

                    state.fade_indicators();

                    EventResult {
                        consumed: true,
                        redraw: true,
                        cancellable: false,
                    }
                }
                _ => return EventResult::NONE,
            }
        };

        self.moved();

        result
    }

    fn key(&mut self, event: &KeyEvent) -> EventResult {
        if event.kind != KeyKind::Down {
            return EventResult::NONE;
        }

        let result = {
            let mut state = self.state.borrow_mut();
            let page = (state.viewport.height * 0.9).max(LINE);
            let max = state.max_offset();
            let mut target = state.target;

            match event.key {
                Key::Up => target.y -= LINE,
                Key::Down => target.y += LINE,
                Key::PageUp => target.y -= page,
                Key::PageDown => target.y += page,
                Key::Home => target.y = 0.0,
                Key::End => target.y = max.y,
                Key::Left => target.x -= LINE,
                Key::Right => target.x += LINE,
                _ => return EventResult::NONE,
            }

            let animation = Animation::ease_out(0.2);

            if !state.scroll_to(target, Some(&animation)) {
                return EventResult::NONE;
            }

            state.show_indicators();
            state.fade_indicators();

            EventResult {
                consumed: true,
                redraw: true,
                cancellable: false,
            }
        };

        self.moved();

        result
    }
}
