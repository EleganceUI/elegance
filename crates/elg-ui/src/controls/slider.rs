//! The slider: a value in a range picked by dragging a thumb along a track, or with the keys. A
//! style draws its three parts, which the slider places itself.

use crate::controls::control::length_here;
use crate::controls::numeric::{IntoNumberBinding, NumberBinding};
use crate::controls::slider_core::{
    Rail, SliderDrag, SliderDragHooks, SliderRange, across, along, knob_fill, knob_thumb,
    knob_track, length_for, offer, sized,
};
use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Number, Prop};
use crate::events::callback;
use crate::events::event_element::{DisabledKey, InControlKey};
use crate::events::focus_ring::Ring;
use crate::events::target::{EventBinding, HandlerRef};
use crate::events::{
    EventHandler, EventResult, HoverDelay, KeyEvent, KeyKind, PointerEvent, contains,
};
use crate::ext::BasicView;
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::styles::redacted::{RedactedKey, paint_placeholder, redaction_prop};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Axis, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{State, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What a [`SliderStyle`] draws its parts from: where the value is and the state of the slider. The
/// reads are tracked, so use them in reactive arguments; the parts are made once.
#[derive(Clone)]
pub struct SliderConfiguration {
    fraction: Rc<dyn Fn() -> f32>,
    axis: Axis,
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

    /// The direction of the slider: from left to right, or from the bottom to the top.
    pub fn axis(&self) -> Axis {
        self.axis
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
///
/// For a vertical slider it is the same turned: the track is offered the height and takes its own width. A style says how
/// thick its parts are by [`SliderConfiguration::axis`].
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

crate::environment::define_style_key! {
    any = AnySliderStyle,
    key = SliderStyleKey,
    trait = SliderStyle,
    name = "elg.slider_style",
    default = KnobSliderStyle::new(),
    any_doc = "A style of sliders as the environment holds it.",
    key_doc = "The style of the sliders below, which is read when a slider is made.",
}

type EditingCallback = Rc<dyn Fn(bool)>;

/// A value in a range, picked by dragging a thumb along a track, or with the arrow keys, Page Up and
/// Page Down, Home and End while it has focus. It takes the width it is offered, and 160 points where
/// that is open; a vertical one does so with the height. The slider writes the value inside the range, and on a step counted from the
/// smallest value.
pub struct Slider {
    value: NumberBinding,
    axis: Axis,
    min: Prop<f64>,
    max: Prop<f64>,
    step: Prop<f64>,
    on_editing_changed: Option<EditingCallback>,
    style: Option<AnySliderStyle>,
}

#[crate::dot_helpers]
impl Slider {
    /// A slider of a number of any type, from 0 to 1.
    pub fn new(value: impl IntoNumberBinding) -> Self {
        Self {
            value: value.into_number_binding(),
            axis: Axis::Horizontal,
            min: Prop::Value(0.0),
            max: Prop::Value(1.0),
            step: Prop::Value(0.0),
            on_editing_changed: None,
            style: None,
        }
    }

    /// The direction it goes in; a vertical one has its smallest value at the bottom.
    pub fn axis(mut self, axis: impl Into<Axis>) -> Self {
        self.axis = axis.into();

        self
    }

    /// The value at the leading end, or at the bottom.
    pub fn min(mut self, min: impl IntoProp<f64>) -> Self {
        self.min = min.into_prop();

        self
    }

    /// The value at the trailing end, or at the top; one that is not above the smallest is the smallest plus 1.
    pub fn max(mut self, max: impl IntoProp<f64>) -> Self {
        self.max = max.into_prop();

        self
    }

    /// The distance between the values it can take; 0 for any, which is 1 for a whole number.
    pub fn step(mut self, step: impl IntoProp<f64>) -> Self {
        self.step = step.into_prop();

        self
    }

    /// Called with true when a drag starts and with false when it ends, for example to do what is
    /// costly only once.
    pub fn on_editing_changed(mut self, action: impl FnMut(bool) + 'static) -> Self {
        self.on_editing_changed = Some(callback::action_of(action));

        self
    }

    /// Overrides the style of this slider.
    pub fn style(mut self, style: impl SliderStyle) -> Self {
        self.style = Some(AnySliderStyle::new(style));

        self
    }
}

impl IntoView for Slider {
    fn into_view(self) -> View {
        View::new(SliderNode {
            value: self.value,
            axis: self.axis,
            min: self.min,
            max: self.max,
            step: self.step,
            on_editing_changed: self.on_editing_changed,
            style: self.style,
        })
    }
}

impl BasicView for Slider {}

struct SliderNode {
    value: NumberBinding,
    axis: Axis,
    min: Prop<f64>,
    max: Prop<f64>,
    step: Prop<f64>,
    on_editing_changed: Option<EditingCallback>,
    style: Option<AnySliderStyle>,
}

impl SliderNode {
    /// What a screen reader is told of the slider, and what it can ask of it.
    fn accessibility(shared: Rc<Shared>) -> crate::accessibility::AccessibilitySpec {
        use crate::accessibility::{AccessRole, AccessibilityActionKind, AccessibilitySpec};

        let shared_for_describe = shared.clone();

        AccessibilitySpec {
            describe: Some(Rc::new(move |info| {
                let range = shared_for_describe.range.get();
                let value = shared_for_describe.value();
                let environment = shared_for_describe.environment.borrow().clone();

                info.role = AccessRole::Slider;
                info.numeric = Some(untrack(|| value.get()));
                info.minimum = Some(range.min);
                info.maximum = Some(range.max);
                info.step = Some(range.increment());
                info.disabled = untrack(|| environment.get::<DisabledKey>());
                info.can_adjust = !info.disabled;
                info.can_set_value = !info.disabled;
                info.can_focus = !info.disabled;
            })),
            perform: Some(Rc::new(move |action| {
                let environment = shared.environment.borrow().clone();

                if untrack(|| environment.get::<DisabledKey>()) {
                    return None;
                }

                let range = shared.range.get();
                let value = shared.value();
                let now = untrack(|| value.get());
                let target = match action.kind {
                    AccessibilityActionKind::Increment => now + range.increment(),
                    AccessibilityActionKind::Decrement => now - range.increment(),
                    AccessibilityActionKind::SetNumeric => action.number,
                    _ => return None,
                };

                Some(Box::new(move || value.set(range.settle(target))) as Box<dyn FnOnce()>)
            })),
            ..AccessibilitySpec::default()
        }
    }

    /// The range the app gives now, as a prop.
    fn range(&self) -> Prop<SliderRange> {
        let (min, max, step) = (self.min.clone(), self.max.clone(), self.step.clone());
        let is_whole = self.value.is_whole();

        Prop::from_environment(move |environment| {
            SliderRange::of(
                is_whole,
                min.get(environment),
                max.get(environment),
                step.get(environment),
            )
        })
    }
}

impl ViewNode for SliderNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let range = self.range();
        let (pressed, hovered, focused) = (State::new(false), State::new(false), State::new(false));
        let shared = Rc::new(Shared {
            value: RefCell::new(self.value.clone()),
            axis: self.axis,
            range: Cell::new(SliderRange::new(0.0, 1.0, 0.0)),
            range_prop: RefCell::new(range.clone()),
            thumb_length: Cell::new(0.0),
            environment: RefCell::new(environment.clone()),
            on_editing_changed: RefCell::new(self.on_editing_changed.clone()),
            version: State::new(0),
        });

        let fraction: Rc<dyn Fn() -> f32> = {
            let shared = shared.clone();

            Rc::new(move || {
                shared.version.get();

                let value = shared.value();
                let range = shared.range_prop.borrow().clone();
                let environment = shared.environment.borrow().clone();

                range.get(&environment).fraction(value.get())
            })
        };
        let enabled: Rc<dyn Fn() -> bool> = {
            let shared = shared.clone();

            Rc::new(move || {
                shared.version.get();

                let environment = shared.environment.borrow().clone();

                !environment.get::<DisabledKey>()
            })
        };
        let configuration = SliderConfiguration {
            fraction: fraction.clone(),
            axis: self.axis,
            pressed,
            hovered,
            focused,
            enabled,
        };

        // The parts are lowered where the controls are, so a selectable text in one is left alone.
        let mut inside = environment.clone();

        inside.set::<InControlKey>(true);

        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| environment.get::<SliderStyleKey>()));
        let parts = [
            style.0.make_track(configuration.clone()),
            style.0.make_fill(configuration.clone()),
            style.0.make_thumb(configuration),
        ];

        let shared_for_access = shared.clone();
        let handler: HandlerRef = Rc::new(RefCell::new(SliderHandler {
            state: SliderState {
                shared: shared.clone(),
                pressed,
                hovered,
                focused,
            },
            drag: SliderDrag::default(),
        }));
        let focus = untrack(|| Ring::focus_of(&environment));
        let id = context.tree().insert(SliderElement {
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: false,
                environment,
            },
            focus: focus.map(|focus| (focus, untrack(|| Ring::of(context.environment())))),
            shared,
            access: None,
            fraction: 0.0,
            default_width: 0.0,
            redacted: None,
        });

        self.bind(context, id, range, fraction);

        let inner = context.with_environment(inside).with_spacer_axis(None);

        for part in parts {
            let part = part.lower(&inner);

            context.tree().attach(id, part);
        }

        let spec = Self::accessibility(shared_for_access);

        context.tree().update_kind::<SliderElement>(id, |element| {
            element.access = Some(spec);

            Change::None
        });

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        // The parts of the style are for one direction.
        if old
            .as_any()
            .and_then(|old| old.downcast_ref::<SliderNode>())
            .is_none_or(|old| old.axis != self.axis)
        {
            return false;
        }

        let environment = context.environment().clone();
        let focus = untrack(|| Ring::focus_of(&environment));
        let mut shared: Option<Rc<Shared>> = None;

        context.tree().update_kind::<SliderElement>(id, |element| {
            element.binding.environment = environment.clone();
            element.focus = focus
                .clone()
                .map(|focus| (focus, untrack(|| Ring::of(&environment))));
            shared = Some(element.shared.clone());

            Change::None
        });

        let Some(shared) = shared else {
            return false;
        };

        let range = self.range();

        *shared.value.borrow_mut() = self.value.clone();
        *shared.range_prop.borrow_mut() = range.clone();
        *shared.environment.borrow_mut() = environment;
        *shared.on_editing_changed.borrow_mut() = self.on_editing_changed.clone();

        let mut ok = context.rebind::<SliderElement, SliderRange>(id, "range", range);
        ok &= context.rebind::<SliderElement, bool>(
            id,
            "enabled",
            Prop::from_environment(|environment| {
                !environment.get::<DisabledKey>() && !environment.get::<RedactedKey>()
            }),
        );
        ok &= context.rebind::<SliderElement, Option<ShapeStyle>>(id, "redacted", redaction_prop());
        ok &= context.rebind::<SliderElement, f32>(
            id,
            "default_width",
            Prop::from_environment(|environment| {
                environment.token_length("classic.size.slider.default_width")
            }),
        );
        ok &= context.rebind::<SliderElement, Ring>(id, "ring", Ring::prop());

        shared.version.set(shared.version.peek() + 1);

        ok
    }
}

impl SliderNode {
    fn bind(
        &self,
        context: &LowerContext,
        id: ElementId,
        range: Prop<SliderRange>,
        fraction: Rc<dyn Fn() -> f32>,
    ) {
        // The range first, so that the first fraction is inside it.
        context.bind_as(id, "range", range, |element: &mut SliderElement, range| {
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

        context.bind_as(
            id,
            "enabled",
            Prop::from_environment(|environment| {
                !environment.get::<DisabledKey>() && !environment.get::<RedactedKey>()
            }),
            |element: &mut SliderElement, enabled| {
                element.binding.enabled = enabled;

                Change::None
            },
        );

        context.bind_as(
            id,
            "redacted",
            redaction_prop(),
            |element: &mut SliderElement, redacted| {
                if element.redacted == redacted {
                    return Change::None;
                }

                element.redacted = redacted;

                Change::Paint
            },
        );

        context.bind_as(
            id,
            "default_width",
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

        context.bind_as(
            id,
            "ring",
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
    value: RefCell<NumberBinding>,
    axis: Axis,
    range: Cell<SliderRange>,
    range_prop: RefCell<Prop<SliderRange>>,
    /// The length of the thumb along the slider, from the last arrangement.
    thumb_length: Cell<f32>,
    environment: RefCell<EnvironmentValues>,
    on_editing_changed: RefCell<Option<EditingCallback>>,
    version: State<u64>,
}

impl Shared {
    fn value(&self) -> NumberBinding {
        self.value.borrow().clone()
    }

    fn rail(&self, frame: Rect) -> Rail {
        Rail {
            axis: self.axis,
            frame,
            thumb: self.thumb_length.get(),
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
    redacted: Option<ShapeStyle>,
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

        let axis = self.shared.axis;
        let length = length_for(axis, proposal, self.default_width);
        let thumb = layout.size_that_fits(thumb, ProposedSize::default());
        let room = (length - along(axis, thumb)).max(0.0);
        let track = layout.size_that_fits(track, offer(axis, Some(room), None));

        sized(axis, length, across(axis, thumb).max(across(axis, track)))
    }

    fn arrange(&mut self, layout: &mut Layout<'_>, id: ElementId, bounds: Rect, _: ProposedSize) {
        let Some([track, fill, thumb]) = Self::parts(layout, id) else {
            return;
        };

        let axis = self.shared.axis;
        let thumb_size = layout.size_that_fits(thumb, ProposedSize::default());

        self.shared.thumb_length.set(along(axis, thumb_size));

        let rail = self.shared.rail(bounds);
        let whole = rail.offer(rail.length(), None);
        let track_size = layout.size_that_fits(track, whole);

        layout.place(track, rail.place_from(track_size, 0.0), whole);

        let filled = rail.offer(
            self.fraction * rail.length(),
            Some(across(axis, track_size)),
        );
        let fill_size = layout.size_that_fits(fill, filled);

        layout.place(fill, rail.place_from(fill_size, 0.0), filled);
        layout.place(
            thumb,
            rail.place(thumb_size, self.fraction),
            ProposedSize::default(),
        );
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(fill) = &self.redacted {
            let (bar, radius) = self.shared.rail(layout.frame_of(id)).placeholder();

            paint_placeholder(bar, fill, radius, list);

            return;
        }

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

struct SliderState {
    shared: Rc<Shared>,
    pressed: State<bool>,
    hovered: State<bool>,
    focused: State<bool>,
}

impl SliderState {
    fn enabled(&self) -> bool {
        let environment = self.shared.environment.borrow().clone();

        untrack(|| !environment.get::<DisabledKey>() && !environment.get::<RedactedKey>())
    }

    /// Writes `value`, on a step and inside the range.
    fn write(&self, value: f64) {
        self.shared
            .value()
            .set(self.shared.range.get().settle(value));
    }
}

impl SliderDragHooks<()> for SliderState {
    fn enabled(&self) -> bool {
        SliderState::enabled(self)
    }

    fn axis(&self) -> Axis {
        self.shared.axis
    }

    fn pick_target(&self, _: Point, _: Rect) {}

    fn on_activate(&self, _: ()) {}

    fn on_pressed(&self, target: Option<()>) {
        self.pressed.set(target.is_some());
    }

    fn on_editing(&self, editing: bool) {
        let action = self.shared.on_editing_changed.borrow().clone();

        if let Some(action) = action {
            action(editing);
        }
    }

    fn write_at(&self, _: (), at: Point, frame: Rect) {
        let range = self.shared.range.get();
        let fraction = self.shared.rail(frame).fraction_at(at);

        self.write(range.value_at(fraction));
    }
}

struct SliderHandler {
    state: SliderState,
    drag: SliderDrag<()>,
}

impl EventHandler for SliderHandler {
    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        self.drag.handle_pointer(event, frame, &self.state)
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        self.state.hovered.set(inside);

        EventResult::NONE
    }

    /// The thumb follows the pointer at once.
    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay::default())
    }

    fn focus(&mut self, focused: bool) -> EventResult {
        self.state.focused.set(focused);

        EventResult::NONE
    }

    fn focusable(&self) -> bool {
        self.state.enabled()
    }

    fn key(&mut self, event: &KeyEvent) -> EventResult {
        if event.kind != KeyKind::Down || !self.state.enabled() {
            return EventResult::NONE;
        }

        let range = self.state.shared.range.get();
        let now = untrack(|| self.state.shared.value().get());
        let Some(target) = range.key_target(now, event.key) else {
            return EventResult::NONE;
        };

        self.state.write(target);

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

    /// How thick the track and the fill are.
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
}

impl SliderStyle for KnobSliderStyle {
    fn make_track(&self, slider: SliderConfiguration) -> View {
        knob_track(self.track.clone(), self.thickness(), slider.axis())
    }

    fn make_fill(&self, slider: SliderConfiguration) -> View {
        knob_fill(
            self.fill.clone(),
            self.thickness(),
            slider.axis(),
            Rc::new(move || slider.is_enabled()),
        )
    }

    /// Two knobs on one another, of which the one with the shadow shows while enabled and the one
    /// without while disabled.
    fn make_thumb(&self, slider: SliderConfiguration) -> View {
        let size = self
            .knob_size
            .unwrap_or_else(|| length_here("classic.size.slider.knob"));
        let (enabled, pressed, hovered) = (slider.clone(), slider.clone(), slider);

        knob_thumb(
            size,
            Rc::new(move || enabled.is_enabled()),
            Rc::new(move || pressed.is_pressed()),
            Rc::new(move || hovered.is_hovered()),
        )
    }
}
