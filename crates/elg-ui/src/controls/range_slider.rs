//! The range slider: a dual-thumb interval control bound to `(f32, f32)` or `RangeInclusive<f32>`.
//! A style draws the track, active fill segment, and thumbs, which the range slider places itself.

use crate::accessibility::{AccessRole, AccessibilitySpec, with_accessibility};
use crate::controls::control::{IntoBinding, length_here, shadow_here};
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::{IntoProp, Number, Prop};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::callback;
use crate::events::event_element::{DisabledKey, InControlKey};
use crate::events::focus_ring::Ring;
use crate::events::target::{EventBinding, HandlerRef};
use crate::events::{
    EventHandler, EventResult, HoverDelay, KeyEvent, KeyKind, PointerEvent, PointerKind, contains,
};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::paint::DisplayList;
use crate::graphics::shapes::Shape;
use crate::layout::Layout;
use crate::layout::modifiers::{FrameOptions, ViewExt};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, PointerButton, PointerSource};
use elg_reactive::{Binding, State, untrack};
use std::cell::{Cell, RefCell};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// Which thumb of a [`RangeSlider`] is being interacted with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeThumb {
    Low,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Bounds {
    min: f32,
    max: f32,
    step: f32,
    min_distance: f32,
}

impl Bounds {
    fn new(min: f32, max: f32, step: f32, min_distance: f32) -> Self {
        let limit = f32::MAX / 4.0;
        let min = if min.is_finite() {
            min.clamp(-limit, limit)
        } else {
            0.0
        };
        let max = if max.is_finite() && max > min {
            max.min(limit)
        } else {
            min + 1.0
        };
        let span = (max - min).max(f32::EPSILON);
        let step = if step.is_finite() && step > 0.0 {
            step
        } else {
            0.0
        };
        let min_distance = if min_distance.is_finite() {
            min_distance.clamp(0.0, span)
        } else {
            0.0
        };

        Self {
            min,
            max,
            step,
            min_distance,
        }
    }

    fn normalize(self, low: f32, high: f32) -> (f32, f32) {
        let a = if low.is_finite() {
            low.clamp(self.min, self.max)
        } else {
            self.min
        };
        let b = if high.is_finite() {
            high.clamp(self.min, self.max)
        } else {
            self.max
        };
        let (mut lo, mut hi) = if a <= b { (a, b) } else { (b, a) };

        if hi - lo < self.min_distance {
            hi = (lo + self.min_distance).min(self.max);
            lo = (hi - self.min_distance).max(self.min);
        }

        (lo, hi)
    }

    fn fraction(self, value: f32) -> f32 {
        let f = (value - self.min) / (self.max - self.min);
        if f.is_nan() { 0.0 } else { f.clamp(0.0, 1.0) }
    }

    fn snap(self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.min;
        }
        let snapped = if self.step > 0.0 {
            self.min + ((value - self.min) / self.step).round() * self.step
        } else {
            value
        };
        snapped.clamp(self.min, self.max)
    }

    fn increment(self) -> f32 {
        if self.step > 0.0 {
            self.step
        } else {
            (self.max - self.min) / 20.0
        }
    }

    fn page(self) -> f32 {
        self.increment().max((self.max - self.min) / 10.0)
    }
}

/// What a [`RangeSliderStyle`] draws its track, active fill, and thumbs from.
#[derive(Clone)]
pub struct RangeSliderConfiguration {
    low_fraction: Rc<dyn Fn() -> f32>,
    high_fraction: Rc<dyn Fn() -> f32>,
    active_thumb: State<RangeThumb>,
    pressed_thumb: State<Option<RangeThumb>>,
    hovered: State<bool>,
    focused: State<bool>,
    enabled: Rc<dyn Fn() -> bool>,
}

impl RangeSliderConfiguration {
    /// Leading thumb position in `0.0..=1.0`. A tracked read.
    pub fn low_fraction(&self) -> f32 {
        (self.low_fraction)()
    }

    /// Trailing thumb position in `0.0..=1.0`. A tracked read.
    pub fn high_fraction(&self) -> f32 {
        (self.high_fraction)()
    }

    /// Which thumb currently owns keyboard/drag focus. A tracked read.
    pub fn active_thumb(&self) -> RangeThumb {
        self.active_thumb.get()
    }

    /// Whether `thumb` is currently being dragged. A tracked read.
    pub fn is_thumb_pressed(&self, thumb: RangeThumb) -> bool {
        self.pressed_thumb.get() == Some(thumb)
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed_thumb.get().is_some()
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered.get()
    }

    pub fn is_focused(&self) -> bool {
        self.focused.get()
    }

    pub fn is_enabled(&self) -> bool {
        (self.enabled)()
    }
}

/// How a range slider looks. The control handles pointer dragging, thumb clamping, keys, and focus;
/// the style draws the track, the active range fill, and the two thumbs.
pub trait RangeSliderStyle: 'static {
    fn make_track(&self, slider: RangeSliderConfiguration) -> View;
    fn make_fill(&self, slider: RangeSliderConfiguration) -> View;
    fn make_thumb(&self, slider: RangeSliderConfiguration, thumb: RangeThumb) -> View;
}

/// A style of range sliders as the environment holds it.
#[derive(Clone)]
pub struct AnyRangeSliderStyle(Rc<dyn RangeSliderStyle>);

impl AnyRangeSliderStyle {
    pub fn new(style: impl RangeSliderStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the range sliders below, which is read when a range slider is made.
pub struct RangeSliderStyleKey;

impl EnvironmentKey for RangeSliderStyleKey {
    type Value = AnyRangeSliderStyle;

    const NAME: &'static str = "elg.range_slider_style";

    fn default_value(_: &EnvironmentValues) -> AnyRangeSliderStyle {
        AnyRangeSliderStyle::new(KnobRangeSliderStyle::new())
    }
}

/// The style of the range sliders inside a view.
#[crate::dot_helpers]
pub trait RangeSliderExt: IntoView + Sized {
    fn range_slider_style(self, style: impl RangeSliderStyle) -> View {
        self.environment::<RangeSliderStyleKey>(AnyRangeSliderStyle::new(style))
    }
}

impl<V: IntoView> RangeSliderExt for V {}

/// A dual-thumb slider bound to an interval (`RangeInclusive<f32>` or `(f32, f32)`).
pub struct RangeSlider {
    value: Binding<(f32, f32)>,
    min: Prop<f32>,
    max: Prop<f32>,
    step: Prop<f32>,
    min_distance: Prop<f32>,
    on_editing_changed: Option<Rc<dyn Fn(bool)>>,
}

#[crate::dot_helpers]
impl RangeSlider {
    /// Creates a range slider bound to a `RangeInclusive<f32>` state or binding.
    pub fn new(range: impl IntoBinding<RangeInclusive<f32>>) -> Self {
        let binding = range.into_binding();
        let mapped = Binding::new(
            move || {
                let r = binding.get();
                (*r.start(), *r.end())
            },
            move |(lo, hi)| binding.set(lo..=hi),
        );

        Self::tuple(mapped)
    }

    /// Creates a range slider bound directly to a `(f32, f32)` state or binding.
    pub fn tuple(range: impl IntoBinding<(f32, f32)>) -> Self {
        Self {
            value: range.into_binding(),
            min: 0.0_f32.into_prop(),
            max: 1.0_f32.into_prop(),
            step: 0.0_f32.into_prop(),
            min_distance: 0.0_f32.into_prop(),
            on_editing_changed: None,
        }
    }

    /// The value at the leading end (defaults to `0.0`).
    pub fn min(mut self, min: impl IntoProp<f32>) -> Self {
        self.min = min.into_prop();

        self
    }

    /// The value at the trailing end (defaults to `1.0`).
    pub fn max(mut self, max: impl IntoProp<f32>) -> Self {
        self.max = max.into_prop();

        self
    }

    /// Step granularity between allowed values; `0.0` for continuous.
    pub fn step(mut self, step: impl IntoProp<f32>) -> Self {
        self.step = step.into_prop();

        self
    }

    /// Minimum allowed gap between low and high values (defaults to `0.0`).
    pub fn min_distance(mut self, distance: impl IntoProp<f32>) -> Self {
        self.min_distance = distance.into_prop();

        self
    }

    /// Called with `true` when dragging begins and `false` when it ends.
    pub fn on_editing_changed(mut self, action: impl FnMut(bool) + 'static) -> Self {
        self.on_editing_changed = Some(callback::action_of(action));

        self
    }
}

impl IntoView for RangeSlider {
    fn into_view(self) -> View {
        let value = self.value;
        let control = View::new(RangeSliderNode {
            value,
            min: self.min,
            max: self.max,
            step: self.step,
            min_distance: self.min_distance,
            on_editing_changed: self.on_editing_changed,
        });

        with_accessibility(
            control,
            AccessibilitySpec {
                role: Some(AccessRole::Slider),
                value: Some(Prop::from_fn(move || {
                    let (lo, hi) = value.get();
                    format!("{lo:.2}..={hi:.2}")
                })),
                ..AccessibilitySpec::default()
            },
        )
    }
}

struct RangeSliderNode {
    value: Binding<(f32, f32)>,
    min: Prop<f32>,
    max: Prop<f32>,
    step: Prop<f32>,
    min_distance: Prop<f32>,
    on_editing_changed: Option<Rc<dyn Fn(bool)>>,
}

struct Shared {
    value: Binding<(f32, f32)>,
    bounds: Cell<Bounds>,
    thumb_width: Cell<f32>,
    active_thumb: State<RangeThumb>,
    pressed_thumb: State<Option<RangeThumb>>,
    hovered: State<bool>,
    focused: State<bool>,
    environment: EnvironmentValues,
    on_editing_changed: Option<Rc<dyn Fn(bool)>>,
}

impl Shared {
    fn enabled(&self) -> bool {
        untrack(|| !self.environment.get::<DisabledKey>())
    }

    fn normalized(&self) -> (f32, f32) {
        let (lo, hi) = untrack(|| self.value.get());
        self.bounds.get().normalize(lo, hi)
    }

    fn fraction_for_x(&self, x: f32, frame: Rect) -> f32 {
        let half = self.thumb_width.get() * 0.5;
        let travel = (frame.width - self.thumb_width.get()).max(1.0);
        ((x - frame.x - half) / travel).clamp(0.0, 1.0)
    }

    fn set_thumb(&self, thumb: RangeThumb, raw: f32) {
        let b = self.bounds.get();
        let (lo, hi) = self.normalized();
        let snapped = b.snap(raw);
        let next = match thumb {
            RangeThumb::Low => {
                let clamped = snapped.clamp(b.min, (hi - b.min_distance).max(b.min));
                (clamped, hi)
            }
            RangeThumb::High => {
                let clamped = snapped.clamp((lo + b.min_distance).min(b.max), b.max);
                (lo, clamped)
            }
        };
        if (next.0 - lo).abs() > 1e-6 || (next.1 - hi).abs() > 1e-6 {
            self.value.set(next);
        }
    }
}

struct RangeSliderHandler {
    shared: Rc<Shared>,
    dragging: Option<RangeThumb>,
    touch_pending: Option<(Point, RangeThumb)>,
}

impl EventHandler for RangeSliderHandler {
    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        if event.kind == PointerKind::Cancel {
            self.touch_pending = None;
            if self.dragging.take().is_some() {
                self.shared.pressed_thumb.set(None);
                if let Some(cb) = &self.shared.on_editing_changed {
                    cb(false);
                }
            }
            return EventResult::NONE;
        }

        if event.button != PointerButton::Left {
            return EventResult::NONE;
        }

        match event.kind {
            PointerKind::Down => {
                if !self.shared.enabled() {
                    return EventResult {
                        consumed: true,
                        cancellable: true,
                        ..EventResult::NONE
                    };
                }

                let b = self.shared.bounds.get();
                let (lo, hi) = self.shared.normalized();
                let frac = self.shared.fraction_for_x(event.location.x, frame);
                let lo_frac = b.fraction(lo);
                let hi_frac = b.fraction(hi);
                let dist_lo = (frac - lo_frac).abs();
                let dist_hi = (frac - hi_frac).abs();

                let thumb = if (dist_lo - dist_hi).abs() < 1e-4 {
                    if frac > hi_frac {
                        RangeThumb::High
                    } else {
                        RangeThumb::Low
                    }
                } else if dist_lo < dist_hi {
                    RangeThumb::Low
                } else {
                    RangeThumb::High
                };

                // On touch, defer mutation until horizontal drag locks or release (tap), so a
                // vertical touch scroll starting over the slider does not jump its value.
                if event.source == PointerSource::Touch {
                    self.touch_pending = Some((event.window_location, thumb));

                    return EventResult {
                        consumed: true,
                        redraw: false,
                        cancellable: true,
                    };
                }

                self.dragging = Some(thumb);
                self.shared.active_thumb.set(thumb);
                self.shared.pressed_thumb.set(Some(thumb));
                if let Some(cb) = &self.shared.on_editing_changed {
                    cb(true);
                }

                let target = b.min + frac * (b.max - b.min);
                self.shared.set_thumb(thumb, target);

                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            PointerKind::Move => {
                if let Some((start, thumb)) = self.touch_pending {
                    if !self.shared.enabled() {
                        self.touch_pending = None;

                        return EventResult::consumed();
                    }

                    let dx = event.window_location.x - start.x;
                    let dy = event.window_location.y - start.y;

                    if dx.abs() < 6.0 || dx.abs() < dy.abs() {
                        return EventResult {
                            consumed: true,
                            redraw: false,
                            cancellable: true,
                        };
                    }

                    self.touch_pending = None;
                    self.dragging = Some(thumb);
                    self.shared.active_thumb.set(thumb);
                    self.shared.pressed_thumb.set(Some(thumb));
                    if let Some(cb) = &self.shared.on_editing_changed {
                        cb(true);
                    }
                }

                let Some(thumb) = self.dragging else {
                    return EventResult::NONE;
                };
                if !self.shared.enabled() {
                    return EventResult::consumed();
                }

                let b = self.shared.bounds.get();
                let frac = self.shared.fraction_for_x(event.location.x, frame);
                let target = b.min + frac * (b.max - b.min);
                self.shared.set_thumb(thumb, target);

                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            PointerKind::Up => {
                if let Some((_, thumb)) = self.touch_pending.take() {
                    if self.shared.enabled() && contains(frame, event.location) {
                        let b = self.shared.bounds.get();
                        let frac = self.shared.fraction_for_x(event.location.x, frame);
                        let target = b.min + frac * (b.max - b.min);

                        self.shared.active_thumb.set(thumb);
                        if let Some(cb) = &self.shared.on_editing_changed {
                            cb(true);
                        }
                        self.shared.set_thumb(thumb, target);
                        if let Some(cb) = &self.shared.on_editing_changed {
                            cb(false);
                        }
                    }

                    return EventResult {
                        consumed: true,
                        redraw: true,
                        cancellable: false,
                    };
                }

                if self.dragging.take().is_some() {
                    self.shared.pressed_thumb.set(None);
                    if let Some(cb) = &self.shared.on_editing_changed {
                        cb(false);
                    }
                    return EventResult {
                        consumed: true,
                        redraw: true,
                        cancellable: false,
                    };
                }
                EventResult::NONE
            }
            PointerKind::Cancel | PointerKind::Hover => EventResult::NONE,
        }
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        self.shared.hovered.set(inside);
        EventResult::NONE
    }

    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay::default())
    }

    fn focusable(&self) -> bool {
        self.shared.enabled()
    }

    fn focus(&mut self, focused: bool) -> EventResult {
        self.shared.focused.set(focused);
        EventResult {
            consumed: false,
            redraw: true,
            cancellable: false,
        }
    }

    fn key(&mut self, event: &KeyEvent) -> EventResult {
        if event.kind != KeyKind::Down || !self.shared.enabled() {
            return EventResult::NONE;
        }

        let thumb = if event.modifiers.shift {
            RangeThumb::High
        } else {
            untrack(|| self.shared.active_thumb.get())
        };
        let b = self.shared.bounds.get();
        let (lo, hi) = self.shared.normalized();
        let current = match thumb {
            RangeThumb::Low => lo,
            RangeThumb::High => hi,
        };

        let next = match event.key {
            Key::Right | Key::Up => current + b.increment(),
            Key::Left | Key::Down => current - b.increment(),
            Key::PageUp => current + b.page(),
            Key::PageDown => current - b.page(),
            Key::Home => b.min,
            Key::End => b.max,
            _ => return EventResult::NONE,
        };

        self.shared.active_thumb.set(thumb);
        self.shared.set_thumb(thumb, next);

        EventResult {
            consumed: true,
            redraw: true,
            cancellable: false,
        }
    }
}

struct RangeSliderElement {
    shared: Rc<Shared>,
    binding: EventBinding,
    focus: Option<(crate::events::focus::FocusManager, Ring)>,
}

impl ElementKind for RangeSliderElement {
    fn name(&self) -> &'static str {
        "RangeSlider"
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let children = layout.children(id);
        let (track, low_thumb, high_thumb) = match children.as_slice() {
            [t, _, lo, hi, ..] => (*t, *lo, *hi),
            _ => return Size::default(),
        };

        let lo_size = layout.size_that_fits(low_thumb, ProposedSize::default());
        let hi_size = layout.size_that_fits(high_thumb, ProposedSize::default());
        let thumb_w = lo_size.width.max(hi_size.width);
        let thumb_h = lo_size.height.max(hi_size.height);
        self.shared.thumb_width.set(thumb_w);

        let track_size = layout.size_that_fits(
            track,
            ProposedSize {
                width: proposal.width,
                height: None,
            },
        );
        let width = proposal
            .width
            .filter(|w| w.is_finite())
            .unwrap_or_else(|| (thumb_w * 4.0).max(120.0));
        let height = thumb_h.max(track_size.height).max(20.0);

        Size::new(width.max(thumb_w), height)
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        _proposal: ProposedSize,
    ) {
        let children = layout.children(id);
        let (track, fill, low_thumb, high_thumb) = match children.as_slice() {
            [t, f, lo, hi, ..] => (*t, *f, *lo, *hi),
            _ => return,
        };

        let lo_size = layout.size_that_fits(low_thumb, ProposedSize::default());
        let hi_size = layout.size_that_fits(high_thumb, ProposedSize::default());
        let thumb_w = lo_size.width.max(hi_size.width);
        self.shared.thumb_width.set(thumb_w);

        let b = self.shared.bounds.get();
        let (lo, hi) = self.shared.normalized();
        let lo_frac = b.fraction(lo);
        let hi_frac = b.fraction(hi);
        let half = thumb_w * 0.5;
        let travel = (bounds.width - thumb_w).max(0.0);
        let lo_cx = bounds.x + half + lo_frac * travel;
        let hi_cx = bounds.x + half + hi_frac * travel;

        let track_size = layout.size_that_fits(
            track,
            ProposedSize {
                width: Some(bounds.width),
                height: None,
            },
        );
        let track_y = bounds.y + (bounds.height - track_size.height) * 0.5;
        layout.place(
            track,
            Point::new(bounds.x, track_y),
            ProposedSize {
                width: Some(bounds.width),
                height: Some(track_size.height),
            },
        );

        let fill_w = (hi_cx - lo_cx).max(0.0);
        let fill_size = layout.size_that_fits(
            fill,
            ProposedSize {
                width: Some(fill_w),
                height: None,
            },
        );
        let fill_y = bounds.y + (bounds.height - fill_size.height) * 0.5;
        layout.place(
            fill,
            Point::new(lo_cx, fill_y),
            ProposedSize {
                width: Some(fill_w),
                height: Some(fill_size.height),
            },
        );

        layout.place(
            low_thumb,
            Point::new(
                lo_cx - lo_size.width * 0.5,
                bounds.y + (bounds.height - lo_size.height) * 0.5,
            ),
            ProposedSize {
                width: Some(lo_size.width),
                height: Some(lo_size.height),
            },
        );
        layout.place(
            high_thumb,
            Point::new(
                hi_cx - hi_size.width * 0.5,
                bounds.y + (bounds.height - hi_size.height) * 0.5,
            ),
            ProposedSize {
                width: Some(hi_size.width),
                height: Some(hi_size.height),
            },
        );
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let children = layout.children(id);
        let (track, fill, low_thumb, high_thumb) = match children.as_slice() {
            [t, f, lo, hi, ..] => (*t, *f, *lo, *hi),
            _ => return,
        };

        layout.paint(track, list);
        layout.paint(fill, list);

        // Paint the active thumb on top so overlapping thumbs show the one being adjusted.
        if untrack(|| self.shared.active_thumb.get()) == RangeThumb::Low {
            layout.paint(high_thumb, list);
            layout.paint(low_thumb, list);
        } else {
            layout.paint(low_thumb, list);
            layout.paint(high_thumb, list);
        }

        if let Some((focus, ring)) = &self.focus {
            ring.paint(focus, id, layout.frame_of(id), None, list);
        }
    }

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

// TODO(update): update in place (`ViewNode::update`) by rebinding bounds and range value.
impl ViewNode for RangeSliderNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let style = untrack(|| environment.get::<RangeSliderStyleKey>());
        let initial_bounds = untrack(|| {
            Bounds::new(
                self.min.get(&environment),
                self.max.get(&environment),
                self.step.get(&environment),
                self.min_distance.get(&environment),
            )
        });

        let shared = Rc::new(Shared {
            value: self.value,
            bounds: Cell::new(initial_bounds),
            thumb_width: Cell::new(18.0),
            active_thumb: State::new(RangeThumb::Low),
            pressed_thumb: State::new(None),
            hovered: State::new(false),
            focused: State::new(false),
            environment: environment.clone(),
            on_editing_changed: self.on_editing_changed.clone(),
        });

        let config = RangeSliderConfiguration {
            low_fraction: {
                let shared = shared.clone();
                Rc::new(move || {
                    let (lo, hi) = shared.value.get();
                    let b = shared.bounds.get();
                    let (lo, _) = b.normalize(lo, hi);
                    b.fraction(lo)
                })
            },
            high_fraction: {
                let shared = shared.clone();
                Rc::new(move || {
                    let (lo, hi) = shared.value.get();
                    let b = shared.bounds.get();
                    let (_, hi) = b.normalize(lo, hi);
                    b.fraction(hi)
                })
            },
            active_thumb: shared.active_thumb,
            pressed_thumb: shared.pressed_thumb,
            hovered: shared.hovered,
            focused: shared.focused,
            enabled: {
                let env = environment.clone();
                Rc::new(move || !env.get::<DisabledKey>())
            },
        };

        let handler: HandlerRef = Rc::new(RefCell::new(RangeSliderHandler {
            shared: shared.clone(),
            dragging: None,
            touch_pending: None,
        }));
        let focus = untrack(|| Ring::focus_of(&environment));
        let id = context.tree().insert(RangeSliderElement {
            shared: shared.clone(),
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: false,
                environment: environment.clone(),
            },
            focus: focus.map(|f| (f, untrack(|| Ring::of(&environment)))),
        });

        context.bind(
            id,
            Prop::from_environment(|env| !env.get::<DisabledKey>()),
            |el: &mut RangeSliderElement, enabled| {
                el.binding.enabled = enabled;
                Change::None
            },
        );

        let (min_p, max_p, step_p, dist_p) = (
            self.min.clone(),
            self.max.clone(),
            self.step.clone(),
            self.min_distance.clone(),
        );
        let value = self.value;
        context.bind(
            id,
            Prop::from_environment(move |env| {
                let b = Bounds::new(
                    min_p.get(env),
                    max_p.get(env),
                    step_p.get(env),
                    dist_p.get(env),
                );
                let (lo, hi) = value.get();
                let (lo, hi) = b.normalize(lo, hi);
                (b, lo, hi)
            }),
            move |el: &mut RangeSliderElement, (b, _, _)| {
                el.shared.bounds.set(b);
                Change::Layout
            },
        );

        let mut inside = environment;
        inside.set::<InControlKey>(true);
        let child_ctx = context.with_environment(inside).with_spacer_axis(None);

        let track = style.0.make_track(config.clone()).lower(&child_ctx);
        let fill = style.0.make_fill(config.clone()).lower(&child_ctx);
        let low = style
            .0
            .make_thumb(config.clone(), RangeThumb::Low)
            .lower(&child_ctx);
        let high = style
            .0
            .make_thumb(config, RangeThumb::High)
            .lower(&child_ctx);

        let tree = context.tree();
        tree.attach(id, track);
        tree.attach(id, fill);
        tree.attach(id, low);
        tree.attach(id, high);

        id
    }
}

/// The default range slider style, visually matching [`KnobSliderStyle`](crate::KnobSliderStyle).
#[derive(Clone, Default)]
pub struct KnobRangeSliderStyle {
    track: Option<Prop<Color>>,
    fill: Option<Prop<Color>>,
    thickness: Option<f32>,
    thumb_size: Option<f32>,
}

#[crate::dot_helpers]
impl KnobRangeSliderStyle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn track_color(mut self, color: impl IntoProp<Color>) -> Self {
        self.track = Some(color.into_prop());

        self
    }

    pub fn fill_color(mut self, color: impl IntoProp<Color>) -> Self {
        self.fill = Some(color.into_prop());

        self
    }

    pub fn thickness(mut self, thickness: impl Number) -> Self {
        let t = thickness.to_f32();
        self.thickness = Some(if t.is_finite() { t.max(1.0) } else { 4.0 });

        self
    }

    pub fn thumb_size(mut self, size: impl Number) -> Self {
        let s = size.to_f32();
        self.thumb_size = Some(if s.is_finite() { s.max(8.0) } else { 18.0 });

        self
    }

    fn resolved_thickness(&self) -> f32 {
        self.thickness
            .unwrap_or_else(|| length_here("classic.size.slider.track_thickness"))
    }

    fn resolved_thumb(&self) -> f32 {
        self.thumb_size
            .unwrap_or_else(|| length_here("classic.size.slider.knob"))
    }
}

impl RangeSliderStyle for KnobRangeSliderStyle {
    fn make_track(&self, _: RangeSliderConfiguration) -> View {
        let color = self
            .track
            .clone()
            .unwrap_or_else(|| ThemeColor::Outline.into_prop());

        Shape::capsule()
            .fill(Prop::from_environment(
                move |environment: &EnvironmentValues| ShapeStyle::Color(color.get(environment)),
            ))
            .into_view()
            .frame_with(|_| FrameOptions {
                height: Some(self.resolved_thickness()),
                ..FrameOptions::default()
            })
    }

    fn make_fill(&self, slider: RangeSliderConfiguration) -> View {
        let color = self.fill.clone();

        Shape::capsule()
            .fill(Prop::from_environment(
                move |environment: &EnvironmentValues| {
                    let base = match &color {
                        Some(color) => color.get(environment),
                        None => environment.get::<TintKey>(),
                    };

                    ShapeStyle::Color(if slider.is_enabled() {
                        base
                    } else {
                        base.with_opacity(
                            environment.token_opacity("classic.opacity.disabled.slider.fill"),
                        )
                    })
                },
            ))
            .into_view()
            .frame_with(|_| FrameOptions {
                height: Some(self.resolved_thickness()),
                ..FrameOptions::default()
            })
    }

    fn make_thumb(&self, slider: RangeSliderConfiguration, thumb: RangeThumb) -> View {
        let size = self.resolved_thumb();
        let state = slider.clone();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            let base = environment.token_colour("classic.color.slider.knob");

            ShapeStyle::Color(if !state.is_enabled() {
                environment.color(ThemeColor::SurfaceRaised)
            } else if state.is_thumb_pressed(thumb) {
                base.mix(
                    Color::BLACK,
                    environment.token_opacity("classic.opacity.pressed.slider.knob"),
                )
            } else if state.is_hovered() {
                base.mix(
                    environment.get::<TintKey>(),
                    environment.token_opacity("classic.opacity.hover.slider.knob"),
                )
            } else {
                base
            })
        });
        let outline = Prop::from_environment(|environment: &EnvironmentValues| {
            environment
                .color(ThemeColor::Outline)
                .with_opacity(environment.token_opacity("classic.opacity.border.slider_knob"))
        });

        Shape::circle()
            .fill(fill)
            .into_view()
            .overlay(
                Shape::circle().stroke_border(outline, length_here("classic.border.slider.knob")),
            )
            .frame(size, size)
            .shadow(shadow_here("classic.shadow.slider.knob"))
    }
}
