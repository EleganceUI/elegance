//! The slider: a value in a range picked by dragging a thumb along a track, or with the keys. A
//! style draws its three parts, which the slider places itself.

use crate::controls::control::{IntoBinding, length_here, shadow_here};
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::Number;
use crate::environment::prop::{IntoProp, Prop};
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
use crate::stacks::ZStack;
use crate::styles::theme::{ThemeColor, TintKey};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, PointerButton, PointerSource};
use elg_reactive::{Binding, State, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The values a slider goes between, made usable: a minimum, a maximum above it, and a step that is
/// zero for none.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Range {
    min: f32,
    max: f32,
    step: f32,
}

impl Range {
    /// The range for what the app gave. What is not a number, or a maximum that is not above the
    /// minimum, is replaced: the minimum by 0, the maximum by the minimum plus 1, a step by none.
    fn new(min: f32, max: f32, step: f32) -> Self {
        // Far enough in from the ends of what a float holds that the length of the range is a number.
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

        // Where adding 1 changes nothing, the next number is the end.
        let max = if max > min { max } else { next_above(min) };
        let step = if step.is_finite() && step > 0.0 {
            step
        } else {
            0.0
        };

        Self { min, max, step }
    }

    /// Where `value` is in the range, from 0 to 1.
    fn fraction(&self, value: f32) -> f32 {
        let fraction = (value - self.min) / (self.max - self.min);

        if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        }
    }

    /// `value` on a step, counted from the minimum, and inside the range.
    fn settle(&self, value: f32) -> f32 {
        if value.is_nan() {
            return self.min;
        }

        let value = if self.step > 0.0 {
            self.min + ((value - self.min) / self.step).round() * self.step
        } else {
            value
        };

        value.clamp(self.min, self.max)
    }

    /// What an arrow key moves: the step, or a twentieth of the range.
    fn increment(&self) -> f32 {
        if self.step > 0.0 {
            self.step
        } else {
            (self.max - self.min) / 20.0
        }
    }

    /// What Page Up and Page Down move: a tenth of the range, and not less than an increment.
    fn page(&self) -> f32 {
        self.increment().max((self.max - self.min) / 10.0)
    }
}

/// The smallest number above `value`, which is a finite one.
fn next_above(value: f32) -> f32 {
    let bits = value.to_bits();

    f32::from_bits(if value >= 0.0 { bits + 1 } else { bits - 1 })
}

/// What a [`SliderStyle`] draws its parts from: where the value is and the state of the slider. The
/// reads are tracked, so use them in reactive arguments; the parts are made once.
#[derive(Clone)]
pub struct SliderConfiguration {
    fraction: Rc<dyn Fn() -> f32>,
    pressed: State<bool>,
    hovered: State<bool>,
    focused: State<bool>,
    enabled: Rc<dyn Fn() -> bool>,
}

impl SliderConfiguration {
    /// Where the value is between the smallest and the largest, from 0 to 1.
    pub fn fraction(&self) -> f32 {
        (self.fraction)()
    }

    /// Being dragged.
    pub fn is_pressed(&self) -> bool {
        self.pressed.get()
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered.get()
    }

    /// False inside `.disabled(true)`.
    pub fn is_enabled(&self) -> bool {
        (self.enabled)()
    }

    /// Has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused.get()
    }
}

/// How a slider looks, in three parts that the slider places itself, so that a style does not need to
/// know its width: the track, which is offered the length of the slider less the width of the thumb
/// and takes its own height; the fill, over the track from its start to the middle of the thumb; and
/// the thumb, at its own size, in the middle of the value. The slider is as tall as the taller of the
/// track and the thumb. It handles the pointer and the keys; the parts only draw.
pub trait SliderStyle: 'static {
    /// The track. The parts are made once for a slider, where the environment of the slider is
    /// current.
    fn make_track(&self, slider: SliderConfiguration) -> View;

    /// The fill; nothing unless a style makes it.
    fn make_fill(&self, _slider: SliderConfiguration) -> View {
        View::empty()
    }

    /// The thumb.
    fn make_thumb(&self, slider: SliderConfiguration) -> View;
}

/// A style of sliders as the environment holds it.
#[derive(Clone)]
pub struct AnySliderStyle(Rc<dyn SliderStyle>);

impl AnySliderStyle {
    pub fn new(style: impl SliderStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the sliders below, which is read when a slider is made.
pub struct SliderStyleKey;

impl EnvironmentKey for SliderStyleKey {
    type Value = AnySliderStyle;

    const NAME: &'static str = "elg.slider_style";

    fn default_value(_: &EnvironmentValues) -> AnySliderStyle {
        AnySliderStyle::new(KnobSliderStyle::new())
    }
}

/// The style of the sliders inside a view.
#[crate::dot_helpers]
pub trait SliderExt: IntoView + Sized {
    fn slider_style(self, style: impl SliderStyle) -> View {
        self.environment::<SliderStyleKey>(AnySliderStyle::new(style))
    }
}

impl<V: IntoView> SliderExt for V {}

/// A value in a range, picked by dragging a thumb along a track, or with the arrow keys, Page Up and
/// Page Down, Home and End while it has focus. It takes the width it is offered, and 160 points where
/// that is open. The slider writes the value inside the range, and on a step counted from the
/// smallest value.
pub struct Slider {
    value: Binding<f32>,
    min: Prop<f32>,
    max: Prop<f32>,
    step: Prop<f32>,
    on_editing_changed: Option<Rc<dyn Fn(bool)>>,
}

#[crate::dot_helpers]
impl Slider {
    /// A slider from 0 to 1.
    pub fn new(value: impl IntoBinding<f32>) -> Self {
        Self {
            value: value.into_binding(),
            min: Prop::Value(0.0),
            max: Prop::Value(1.0),
            step: Prop::Value(0.0),
            on_editing_changed: None,
        }
    }

    /// The value at the leading end.
    pub fn min(mut self, min: impl IntoProp<f32>) -> Self {
        self.min = min.into_prop();

        self
    }

    /// The value at the trailing end; one that is not above the smallest is the smallest plus 1.
    pub fn max(mut self, max: impl IntoProp<f32>) -> Self {
        self.max = max.into_prop();

        self
    }

    /// The distance between the values it can take; 0 for any.
    pub fn step(mut self, step: impl IntoProp<f32>) -> Self {
        self.step = step.into_prop();

        self
    }

    /// Called with true when a drag starts and with false when it ends, for example to do what is
    /// costly only once.
    pub fn on_editing_changed(mut self, action: impl FnMut(bool) + 'static) -> Self {
        self.on_editing_changed = Some(callback::action_of(action));

        self
    }
}

impl IntoView for Slider {
    fn into_view(self) -> View {
        View::new(SliderNode {
            value: self.value,
            min: self.min,
            max: self.max,
            step: self.step,
            on_editing_changed: self.on_editing_changed,
        })
    }
}

struct SliderNode {
    value: Binding<f32>,
    min: Prop<f32>,
    max: Prop<f32>,
    step: Prop<f32>,
    on_editing_changed: Option<Rc<dyn Fn(bool)>>,
}

impl SliderNode {
    /// What a screen reader is told of the slider, and what it can ask of it.
    fn accessibility(
        &self,
        environment: &EnvironmentValues,
        shared: Rc<Shared>,
    ) -> crate::accessibility::AccessibilitySpec {
        use crate::accessibility::{AccessRole, AccessibilityActionKind, AccessibilitySpec};

        let (value, at) = (self.value, environment.clone());
        let (shared_for_describe, value_for_describe, at_for_describe) =
            (shared.clone(), value, at.clone());

        AccessibilitySpec {
            describe: Some(Rc::new(move |info| {
                let range = shared_for_describe.range.get();

                info.role = AccessRole::Slider;
                info.numeric = Some(f64::from(untrack(|| value_for_describe.get())));
                info.minimum = Some(f64::from(range.min));
                info.maximum = Some(f64::from(range.max));
                info.step = Some(f64::from(range.increment()));
                info.disabled = untrack(|| at_for_describe.get::<DisabledKey>());
                info.can_adjust = !info.disabled;
                info.can_set_value = !info.disabled;
                info.can_focus = !info.disabled;
            })),
            perform: Some(Rc::new(move |action| {
                if untrack(|| at.get::<DisabledKey>()) {
                    return None;
                }

                let range = shared.range.get();
                let now = untrack(|| value.get());
                let target = match action.kind {
                    AccessibilityActionKind::Increment => now + range.increment(),
                    AccessibilityActionKind::Decrement => now - range.increment(),
                    AccessibilityActionKind::SetNumeric => action.number as f32,
                    _ => return None,
                };
                let value = value;

                Some(Box::new(move || value.set(range.settle(target))) as Box<dyn FnOnce()>)
            })),
            ..AccessibilitySpec::default()
        }
    }

    /// The range the app gives now, as a prop.
    fn range(&self) -> Prop<Range> {
        let (min, max, step) = (self.min.clone(), self.max.clone(), self.step.clone());

        Prop::from_environment(move |environment| {
            Range::new(
                min.get(environment),
                max.get(environment),
                step.get(environment),
            )
        })
    }
}

// TODO(update): update in place (`ViewNode::update`): swap the binding and the range, and keep a drag that is going on.
// Until then it is made again where its view changes.
impl ViewNode for SliderNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let range = self.range();
        let (pressed, hovered, focused) = (State::new(false), State::new(false), State::new(false));

        let fraction: Rc<dyn Fn() -> f32> = {
            let (value, range, environment) = (self.value, range.clone(), environment.clone());

            Rc::new(move || range.get(&environment).fraction(value.get()))
        };
        let enabled: Rc<dyn Fn() -> bool> = {
            let environment = environment.clone();

            Rc::new(move || !environment.get::<DisabledKey>())
        };
        let configuration = SliderConfiguration {
            fraction: fraction.clone(),
            pressed,
            hovered,
            focused,
            enabled,
        };

        // The parts are lowered where the controls are, so a selectable text in one is left alone.
        let mut inside = environment.clone();

        inside.set::<InControlKey>(true);

        let style = untrack(|| environment.get::<SliderStyleKey>());
        let parts = [
            style.0.make_track(configuration.clone()),
            style.0.make_fill(configuration.clone()),
            style.0.make_thumb(configuration),
        ];

        let shared = Rc::new(Shared::default());
        let shared_for_access = shared.clone();
        let handler: HandlerRef = Rc::new(RefCell::new(SliderHandler {
            value: self.value,
            on_editing_changed: self.on_editing_changed.clone(),
            environment: environment.clone(),
            shared: shared.clone(),
            pressed,
            hovered,
            focused,
            dragging: false,
            touch_pending: None,
        }));
        let focus = untrack(|| Ring::focus_of(&environment));
        let id = context.tree().insert(SliderElement {
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: false,
                environment: environment.clone(),
            },
            focus: focus.map(|focus| (focus, untrack(|| Ring::of(&environment)))),
            shared,
            access: None,
            fraction: 0.0,
            default_width: 0.0,
        });

        self.bind(context, id, range, fraction);

        let inner = context.with_environment(inside).with_spacer_axis(None);

        for part in parts {
            let part = part.lower(&inner);

            context.tree().attach(id, part);
        }

        let spec = self.accessibility(&environment, shared_for_access);

        context.tree().update_kind::<SliderElement>(id, |element| {
            element.access = Some(spec);

            Change::None
        });

        id
    }
}

impl SliderNode {
    fn bind(
        &self,
        context: &LowerContext,
        id: ElementId,
        range: Prop<Range>,
        fraction: Rc<dyn Fn() -> f32>,
    ) {
        // The range first, so that the first fraction is inside it.
        context.bind(id, range, |element: &mut SliderElement, range| {
            if element.shared.range.replace(range) == range {
                return Change::None;
            }

            Change::Layout
        });

        context.bind(
            id,
            Prop::from_fn(move || fraction()),
            |element: &mut SliderElement, fraction| {
                if element.fraction == fraction {
                    return Change::None;
                }

                element.fraction = fraction;

                Change::Layout
            },
        );

        context.bind(
            id,
            Prop::from_environment(|environment| !environment.get::<DisabledKey>()),
            |element: &mut SliderElement, enabled| {
                element.binding.enabled = enabled;

                Change::None
            },
        );

        context.bind(
            id,
            Prop::from_environment(|environment| {
                environment.token_length("classic.size.slider.default_width")
            }),
            |element: &mut SliderElement, width| {
                if element.default_width == width {
                    return Change::None;
                }

                element.default_width = width;

                Change::Layout
            },
        );

        context.bind(
            id,
            Ring::prop(),
            |element: &mut SliderElement, ring| match &mut element.focus {
                Some((_, current)) if *current != ring => {
                    *current = ring;

                    Change::Paint
                }
                _ => Change::None,
            },
        );
    }
}

/// What the element and its handler both need: the handler is given the frame and nothing else.
struct Shared {
    range: Cell<Range>,
    /// The width of the thumb, from the last arrangement.
    thumb_width: Cell<f32>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            range: Cell::new(Range::new(0.0, 1.0, 0.0)),
            thumb_width: Cell::new(0.0),
        }
    }
}

struct SliderElement {
    binding: EventBinding,
    focus: Option<(crate::events::focus::FocusManager, Ring)>,
    shared: Rc<Shared>,
    /// What a screen reader is told of it.
    access: Option<crate::accessibility::AccessibilitySpec>,
    /// Where the value is, from 0 to 1.
    fraction: f32,
    default_width: f32,
}

impl SliderElement {
    /// The track, the fill and the thumb.
    fn parts(layout: &Layout<'_>, id: ElementId) -> Option<[ElementId; 3]> {
        let children = layout.children(id);

        Some([*children.first()?, *children.get(1)?, *children.get(2)?])
    }
}

impl ElementKind for SliderElement {
    fn name(&self) -> &'static str {
        "Slider"
    }

    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        if let Some(describe) = self
            .access
            .as_ref()
            .and_then(|access| access.describe.as_ref())
        {
            describe(info);
        }
    }

    fn accessibility_action(
        &mut self,
        action: &crate::accessibility::AccessibilityAction,
    ) -> Option<Box<dyn FnOnce()>> {
        self.access
            .as_ref()
            .and_then(|access| access.perform.as_ref())
            .and_then(|perform| perform(action))
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let Some([track, _, thumb]) = Self::parts(layout, id) else {
            return Size::default();
        };

        let width = proposal
            .width
            .filter(|width| width.is_finite())
            .unwrap_or(self.default_width);
        let thumb = layout.size_that_fits(thumb, ProposedSize::default());
        let track = layout.size_that_fits(
            track,
            ProposedSize {
                width: Some((width - thumb.width).max(0.0)),
                height: None,
            },
        );

        Size::new(width, thumb.height.max(track.height))
    }

    fn arrange(&mut self, layout: &mut Layout<'_>, id: ElementId, bounds: Rect, _: ProposedSize) {
        let Some([track, fill, thumb]) = Self::parts(layout, id) else {
            return;
        };

        let thumb_size = layout.size_that_fits(thumb, ProposedSize::default());

        self.shared.thumb_width.set(thumb_size.width);

        let center_y = bounds.y + bounds.height / 2.0;
        let start = bounds.x + thumb_size.width / 2.0;
        let length = (bounds.width - thumb_size.width).max(1.0);

        let along = ProposedSize {
            width: Some(length),
            height: None,
        };
        let track_size = layout.size_that_fits(track, along);

        layout.place(
            track,
            Point::new(start, center_y - track_size.height / 2.0),
            along,
        );

        let thumb_x = start + self.fraction * length;
        let filled = ProposedSize {
            width: Some(thumb_x - start),
            height: Some(track_size.height),
        };
        let fill_size = layout.size_that_fits(fill, filled);

        layout.place(
            fill,
            Point::new(start, center_y - fill_size.height / 2.0),
            filled,
        );
        layout.place(
            thumb,
            Point::new(
                thumb_x - thumb_size.width / 2.0,
                center_y - thumb_size.height / 2.0,
            ),
            ProposedSize::default(),
        );
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        for part in layout.children(id) {
            layout.paint(part, list);
        }

        if let Some((focus, ring)) = &self.focus {
            ring.paint(focus, id, layout.frame_of(id), None, list);
        }
    }

    /// The whole slider takes the pointer; its parts only draw.
    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        _: &mut Vec<ElementId>,
    ) -> bool {
        contains(layout.frame_of(id), point)
    }
}

struct SliderHandler {
    value: Binding<f32>,
    on_editing_changed: Option<Rc<dyn Fn(bool)>>,
    environment: EnvironmentValues,
    shared: Rc<Shared>,
    pressed: State<bool>,
    hovered: State<bool>,
    focused: State<bool>,
    dragging: bool,
    touch_pending: Option<Point>,
}

impl SliderHandler {
    fn enabled(&self) -> bool {
        untrack(|| !self.environment.get::<DisabledKey>())
    }

    fn editing(&self, editing: bool) {
        if let Some(action) = &self.on_editing_changed {
            action(editing);
        }
    }

    /// Writes `value`, on a step and inside the range.
    fn write(&self, value: f32) {
        self.value.set(self.shared.range.get().settle(value));
    }

    /// Writes the value for a pointer at `x`, in the window.
    fn write_at(&self, x: f32, frame: Rect) {
        let range = self.shared.range.get();
        let thumb = self.shared.thumb_width.get();
        let start = frame.x + thumb / 2.0;
        let length = (frame.width - thumb).max(1.0);
        let fraction = ((x - start) / length).clamp(0.0, 1.0);
        let fraction = if fraction.is_nan() { 0.0 } else { fraction };

        self.write(range.min + fraction * (range.max - range.min));
    }

    fn end_drag(&mut self) {
        self.pressed.set(false);

        if std::mem::take(&mut self.dragging) {
            self.editing(false);
        }
    }
}

impl EventHandler for SliderHandler {
    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        if event.kind == PointerKind::Cancel {
            self.touch_pending = None;
            self.end_drag();

            return EventResult::consumed();
        }

        if event.button != PointerButton::Left {
            return EventResult::NONE;
        }

        match event.kind {
            PointerKind::Down => {
                if !self.enabled() {
                    return EventResult {
                        consumed: true,
                        cancellable: true,
                        ..EventResult::NONE
                    };
                }

                // On touch, defer mutation until horizontal drag locks or release (tap), so a
                // vertical touch scroll starting over the slider does not jump its value.
                if event.source == PointerSource::Touch {
                    self.touch_pending = Some(event.window_location);

                    return EventResult {
                        consumed: true,
                        redraw: false,
                        cancellable: true,
                    };
                }

                // A press while one is down, as when its release was lost, goes on the same drag.
                if !std::mem::replace(&mut self.dragging, true) {
                    self.editing(true);
                }

                self.pressed.set(true);
                self.write_at(event.location.x, frame);

                // It follows the pointer itself, so gestures around it cannot take the press.
                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            PointerKind::Move => {
                if let Some(start) = self.touch_pending {
                    if !self.enabled() {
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
                    self.dragging = true;
                    self.editing(true);
                    self.pressed.set(true);
                    self.write_at(event.location.x, frame);

                    return EventResult {
                        consumed: true,
                        redraw: true,
                        cancellable: false,
                    };
                }

                if !self.dragging {
                    return EventResult::NONE;
                }

                self.write_at(event.location.x, frame);

                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            PointerKind::Up => {
                if self.touch_pending.take().is_some() {
                    if self.enabled() && contains(frame, event.location) {
                        self.editing(true);
                        self.write_at(event.location.x, frame);
                        self.editing(false);
                    }

                    return EventResult {
                        consumed: true,
                        redraw: true,
                        cancellable: false,
                    };
                }

                self.end_drag();

                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            _ => EventResult::NONE,
        }
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        self.hovered.set(inside);

        EventResult::NONE
    }

    /// The thumb follows the pointer at once.
    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay::default())
    }

    fn focus(&mut self, focused: bool) -> EventResult {
        self.focused.set(focused);

        EventResult::NONE
    }

    fn focusable(&self) -> bool {
        self.enabled()
    }

    fn key(&mut self, event: &KeyEvent) -> EventResult {
        if event.kind != KeyKind::Down || !self.enabled() {
            return EventResult::NONE;
        }

        let range = self.shared.range.get();
        let now = untrack(|| self.value.get());
        let now = if now.is_nan() { range.min } else { now };

        let target = match event.key {
            Key::Left | Key::Down => now - range.increment(),
            Key::Right | Key::Up => now + range.increment(),
            Key::PageDown => now - range.page(),
            Key::PageUp => now + range.page(),
            Key::Home => range.min,
            Key::End => range.max,
            _ => return EventResult::NONE,
        };

        self.write(target);

        EventResult {
            consumed: true,
            redraw: true,
            cancellable: false,
        }
    }
}

/// A thin capsule track, filled in the tint up to a round knob with a soft shadow and a thin outline.
/// The sizes are the tokens `classic.size.slider.track_thickness` and `classic.size.slider.knob`
/// unless given.
#[derive(Clone, Default)]
pub struct KnobSliderStyle {
    track: Option<Prop<Color>>,
    fill: Option<Prop<Color>>,
    track_thickness: Option<f32>,
    knob_size: Option<f32>,
}

#[crate::dot_helpers]
impl KnobSliderStyle {
    pub fn new() -> Self {
        Self::default()
    }

    /// The colour of the track, instead of the outline of the theme.
    pub fn track(mut self, color: impl IntoProp<Color>) -> Self {
        self.track = Some(color.into_prop());

        self
    }

    /// The colour of the fill, instead of the tint.
    pub fn fill(mut self, color: impl IntoProp<Color>) -> Self {
        self.fill = Some(color.into_prop());

        self
    }

    /// The height of the track and the fill.
    pub fn track_thickness(mut self, thickness: impl Number) -> Self {
        let thickness = thickness.to_f32();
        self.track_thickness = Some(thickness);

        self
    }

    /// The diameter of the knob.
    pub fn knob_size(mut self, size: impl Number) -> Self {
        let size = size.to_f32();
        self.knob_size = Some(size);

        self
    }

    fn thickness(&self) -> f32 {
        self.track_thickness
            .unwrap_or_else(|| length_here("classic.size.slider.track_thickness"))
    }

    /// A knob, with the shadow or without it.
    fn knob(&self, slider: &SliderConfiguration, shadow: bool) -> View {
        let size = self
            .knob_size
            .unwrap_or_else(|| length_here("classic.size.slider.knob"));
        let state = slider.clone();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            let base = environment.token_colour("classic.color.slider.knob");

            ShapeStyle::Color(if !state.is_enabled() {
                environment.color(ThemeColor::SurfaceRaised)
            } else if state.is_pressed() {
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
        let knob = Shape::circle()
            .fill(fill)
            .into_view()
            .overlay(
                Shape::circle().stroke_border(outline, length_here("classic.border.slider.knob")),
            )
            .frame(size, size);

        if shadow {
            knob.shadow(shadow_here("classic.shadow.slider.knob"))
        } else {
            knob
        }
    }
}

impl SliderStyle for KnobSliderStyle {
    fn make_track(&self, _: SliderConfiguration) -> View {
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
                height: Some(self.thickness()),
                ..FrameOptions::default()
            })
    }

    fn make_fill(&self, slider: SliderConfiguration) -> View {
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
                height: Some(self.thickness()),
                ..FrameOptions::default()
            })
    }

    /// Two knobs on one another, of which the one with the shadow shows while enabled and the one
    /// without while disabled.
    fn make_thumb(&self, slider: SliderConfiguration) -> View {
        let (enabled, disabled) = (slider.clone(), slider.clone());

        ZStack::new()
            .child(self.knob(&slider, true).opacity(Prop::from_fn(move || {
                if enabled.is_enabled() { 1.0 } else { 0.0 }
            })))
            .child(self.knob(&slider, false).opacity(Prop::from_fn(move || {
                if disabled.is_enabled() { 0.0 } else { 1.0 }
            })))
            .into_view()
    }
}
