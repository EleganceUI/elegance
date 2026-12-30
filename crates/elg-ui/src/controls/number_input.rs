//! The number input: a number that is typed, stepped with arrows or the keys, or scrubbed by
//! dragging. A style draws the box around the field and the arrows.

use crate::controls::button::{Button, ButtonConfiguration, ButtonStyle};
use crate::controls::control::{IntoBinding, length_here};
use crate::controls::numeric::{
    NumericValue, StepperAccessHooks, StepperAccessSnapshot, stepper_accessibility,
};
use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Number, Prop};
use crate::events::event_element::DisabledKey;
use crate::events::target::{EventBinding, HandlerRef};
use crate::events::{
    EventHandler, EventResult, KeyEvent, KeyKind, PointerEvent, PointerKind, PointerStyle,
};
use crate::ext::BasicView;
use crate::ext::{EventExt, LayoutExt, StyleExt};
use crate::graphics::paint::DisplayList;
use crate::graphics::shapes::Shape;
use crate::layout::Layout;
use crate::stacks::{HStack, VStack};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::text_field::{PlainTextFieldStyle, TextField};
use crate::tree::{ElementId, ElementKind};
use crate::view::when::when;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{
    EdgeInsets, FillRule, LineCap, LineJoin, Path, Point, ProposedSize, Rect, Size, StrokeStyle,
};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, PointerButton, PointerSource};
use elg_reactive::{Binding, State, effect, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What a [`NumberInputStyle`] draws a number input from: the field with the number, the two steps,
/// and the state.
#[derive(Clone)]
pub struct NumberInputConfiguration {
    field: View,
    increment: Rc<dyn Fn()>,
    decrement: Rc<dyn Fn()>,
    can_increment: Rc<dyn Fn() -> bool>,
    can_decrement: Rc<dyn Fn() -> bool>,
    shows_buttons: Rc<dyn Fn() -> bool>,
    mixed: Rc<dyn Fn() -> bool>,
    focused: State<bool>,
    hovered: State<bool>,
    enabled: Rc<dyn Fn() -> bool>,
}

impl NumberInputConfiguration {
    /// The text of the number, which a style places.
    pub fn field(&self) -> View {
        self.field.clone()
    }

    /// Steps the number up by one step.
    pub fn increment(&self) {
        (self.increment)();
    }

    /// Steps it down.
    pub fn decrement(&self) {
        (self.decrement)();
    }

    /// Whether it is below the largest number. A tracked read.
    pub fn can_increment(&self) -> bool {
        (self.can_increment)()
    }

    pub fn can_decrement(&self) -> bool {
        (self.can_decrement)()
    }

    /// Whether the app wants the buttons of the steps shown.
    pub fn shows_buttons(&self) -> bool {
        (self.shows_buttons)()
    }

    /// Whether it stands for several numbers that differ.
    pub fn is_mixed(&self) -> bool {
        (self.mixed)()
    }

    pub fn is_focused(&self) -> bool {
        self.focused.get()
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered.get()
    }

    pub fn is_enabled(&self) -> bool {
        (self.enabled)()
    }
}

/// How a number input looks.
pub trait NumberInputStyle: 'static {
    fn make_body(&self, input: NumberInputConfiguration) -> View;
}

crate::environment::define_style_key! {
    any = AnyNumberInputStyle,
    key = NumberInputStyleKey,
    trait = NumberInputStyle,
    name = "elg.number_input_style",
    default = BoxNumberInputStyle::new(),
    any_doc = "A style of number inputs as the environment holds it.",
    key_doc = "The style of the number inputs below, which is read when one is made.",
}

/// The most digits that a number can be asked to show after the point.
const MOST_DIGITS: usize = 30;
/// The most digits that a number without a number of decimals shows after the point.
const MOST_DECIMALS: usize = 6;
/// What is in the place of the number where it stands for several that differ.
const MIXED: &str = "–";
/// How far the pointer goes before a press scrubs.
const SCRUB_SLOP: f32 = 3.0;
/// How far a scrub goes for a step.
const POINTS_PER_STEP: f32 = 4.0;

/// The text for `value` with `decimals` digits after the point, or as many as it needs, up to 6, for
/// none. Zero is never shown with a minus.
pub fn default_format(value: f64, decimals: Option<usize>) -> String {
    if let Some(decimals) = decimals {
        let text = format!("{value:.decimals$}");

        return if text.chars().all(|c| matches!(c, '-' | '0' | '.')) {
            format!("{:.decimals$}", 0.0)
        } else {
            text
        };
    }

    let mut text = format!("{value:.MOST_DECIMALS$}");

    if text.contains('.') {
        text.truncate(text.trim_end_matches('0').len());

        if text.ends_with('.') {
            text.pop();
        }
    }

    if text == "-0" { "0".to_owned() } else { text }
}

/// The number that `text` is, ignoring spaces and tabs around it; none for what is not a finite
/// number.
pub fn default_parse(text: &str) -> Option<f64> {
    text.trim_matches([' ', '\t'])
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

type Format = Rc<dyn Fn(f64) -> String>;
type Parse = Rc<dyn Fn(&str) -> Option<f64>>;

/// A number that is typed, stepped with the arrows or Up and Down (Shift for ten steps), or scrubbed by
/// dragging sideways on it while it is not being edited. Text that is not a number goes back to the
/// number when the field is left, and the number stays within its range. Typing applies on Enter and
/// when the field is left, unless it is live. Its look is the style's, a box with arrows stacked at
/// its end.
pub struct NumberInput {
    value: NumericValue,
    integer: bool,
    min: Prop<f64>,
    max: Prop<f64>,
    step: Prop<f64>,
    decimals: Prop<i32>,
    format: Option<Format>,
    parse: Option<Parse>,
    live: Prop<bool>,
    mixed: Prop<bool>,
    shows_buttons: Prop<bool>,
    scrubs: Prop<bool>,
    style: Option<AnyNumberInputStyle>,
}

#[crate::dot_helpers]
impl NumberInput {
    /// A number input of a number of floating point.
    pub fn new(value: impl IntoBinding<f64>) -> Self {
        Self::with(NumericValue::F64(value.into_binding()), false)
    }

    /// One of a number of `f32`.
    pub fn float(value: impl IntoBinding<f32>) -> Self {
        Self::with(NumericValue::F32(value.into_binding()), false)
    }

    /// One of a whole number: it is set to whole numbers only, and shows no decimals.
    pub fn integer(value: impl IntoBinding<i32>) -> Self {
        Self::with(NumericValue::I32(value.into_binding()), true)
    }

    fn with(value: NumericValue, integer: bool) -> Self {
        Self {
            value,
            integer,
            min: Prop::Value(f64::NEG_INFINITY),
            max: Prop::Value(f64::INFINITY),
            step: Prop::Value(1.0),
            decimals: Prop::Value(-1),
            format: None,
            parse: None,
            live: Prop::Value(false),
            mixed: Prop::Value(false),
            shows_buttons: Prop::Value(true),
            scrubs: Prop::Value(true),
            style: None,
        }
    }

    /// The smallest number; there is none by default.
    pub fn min(mut self, min: impl IntoProp<f64>) -> Self {
        self.min = min.into_prop();

        self
    }

    /// The largest number; there is none by default.
    pub fn max(mut self, max: impl IntoProp<f64>) -> Self {
        self.max = max.into_prop();

        self
    }

    /// What the arrows, Up and Down (Shift for ten), and each few points scrubbed change it by; 1 by
    /// default.
    pub fn step(mut self, step: impl IntoProp<f64>) -> Self {
        self.step = step.into_prop();

        self
    }

    /// The digits after the point; -1, the default, for as many as the number needs, up to 6.
    pub fn decimals(mut self, decimals: impl IntoProp<i32>) -> Self {
        self.decimals = decimals.into_prop();

        self
    }

    /// The text of a number, and the number of a text (none for what is not one), for units for
    /// example.
    pub fn format(
        mut self,
        format: impl Fn(f64) -> String + 'static,
        parse: impl Fn(&str) -> Option<f64> + 'static,
    ) -> Self {
        self.format = Some(Rc::new(format));
        self.parse = Some(Rc::new(parse));

        self
    }

    /// The text of a number, and the default way of reading a text back as a number: for a field
    /// that shows a number its own way and takes plain numbers.
    pub fn formatter(mut self, format: impl Fn(f64) -> String + 'static) -> Self {
        self.format = Some(Rc::new(format));

        self
    }

    /// The number of a text (none for what is not one), and the default way of writing a number: for
    /// a field that takes more than plain numbers and shows them as it does by default.
    pub fn parser(mut self, parse: impl Fn(&str) -> Option<f64> + 'static) -> Self {
        self.parse = Some(Rc::new(parse));

        self
    }

    /// Applies each valid number in range as it is typed, and not when the field is left.
    pub fn live(mut self, live: impl IntoProp<bool>) -> Self {
        self.live = live.into_prop();

        self
    }

    /// The number stands for several that differ, as the widths of all that is selected: it shows a dash, and a number that
    /// is typed is set, one that the value has already too. Until then there is no number to step or scrub from.
    pub fn mixed(mut self, mixed: impl IntoProp<bool>) -> Self {
        self.mixed = mixed.into_prop();

        self
    }

    /// Whether the style shows the buttons of the steps; they are by default.
    pub fn shows_buttons(mut self, shows: impl IntoProp<bool>) -> Self {
        self.shows_buttons = shows.into_prop();

        self
    }

    /// Whether dragging sideways on the field, while it is not being edited, changes the number; it
    /// does by default. A press that does not drag edits it.
    pub fn scrubs(mut self, scrubs: impl IntoProp<bool>) -> Self {
        self.scrubs = scrubs.into_prop();

        self
    }

    /// Overrides the style of this number input.
    pub fn style(mut self, style: impl NumberInputStyle) -> Self {
        self.style = Some(AnyNumberInputStyle::new(style));

        self
    }
}

impl IntoView for NumberInput {
    fn into_view(self) -> View {
        View::new(self)
    }
}

impl BasicView for NumberInput {}

impl ViewNode for NumberInput {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let logic = Rc::new(Logic::new(self, environment.clone()));
        let (focused, hovered) = (State::new(false), State::new(false));

        logic.follow_value(focused);

        let placeholder = {
            let logic = logic.clone();

            Prop::from_fn(move || if logic.mixed() { MIXED } else { "" }.to_owned())
        };
        let field = TextField::new(placeholder, logic.text_binding())
            .on_submit({
                let logic = logic.clone();

                move || logic.commit()
            })
            .on_key({
                let logic = logic.clone();

                move |event| logic.step_key(event)
            })
            .style(PlainTextFieldStyle)
            .focused(focused.binding());

        let field = {
            let scrub = ScrubArea::view(logic.clone(), focused);

            crate::ext::StyleExt::overlay(field, scrub)
        };

        let enabled: Rc<dyn Fn() -> bool> = {
            let logic = logic.clone();

            Rc::new(move || !logic.disabled())
        };
        let configuration = NumberInputConfiguration {
            field,
            increment: Rc::new({
                let logic = logic.clone();

                move || logic.step_by(1.0)
            }),
            decrement: Rc::new({
                let logic = logic.clone();

                move || logic.step_by(-1.0)
            }),
            can_increment: Rc::new({
                let logic = logic.clone();

                move || {
                    !logic.disabled()
                        && !logic.mixed()
                        && logic.value_get() < logic.effective_bounds().1
                }
            }),
            can_decrement: Rc::new({
                let logic = logic.clone();

                move || {
                    !logic.disabled()
                        && !logic.mixed()
                        && logic.value_get() > logic.effective_bounds().0
                }
            }),
            shows_buttons: Rc::new({
                let logic = logic.clone();

                move || logic.shows_buttons()
            }),
            mixed: Rc::new({
                let logic = logic.clone();

                move || logic.mixed()
            }),
            focused,
            hovered,
            enabled,
        };
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| environment.get::<NumberInputStyleKey>()));
        let body = style
            .0
            .make_body(configuration)
            .on_pointer_enter(move || hovered.set(true))
            .on_pointer_leave(move || hovered.set(false));

        let element = body.lower(context);
        let spec = logic.accessibility();
        let id = crate::accessibility::wrap_element(context, element, spec);

        context.tree().keep_binding(id, "number_input_logic", logic);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<NumberInput>())
        else {
            return false;
        };

        if self.integer != old.integer {
            return false;
        }

        let Some(logic) = context
            .tree()
            .binding(id, "number_input_logic")
            .and_then(|entry| entry.downcast::<Logic>().ok())
        else {
            return false;
        };

        *logic.config.borrow_mut() = LogicConfig::new(self, context.environment().clone());
        logic.version.set(logic.version.peek() + 1);

        true
    }
}

impl Logic {
    /// What a screen reader is told of the number input, and what it can ask of it.
    fn accessibility(self: &Rc<Self>) -> crate::accessibility::AccessibilitySpec {
        let (snap_logic, inc_logic, dec_logic, set_logic) =
            (self.clone(), self.clone(), self.clone(), self.clone());

        stepper_accessibility(StepperAccessHooks {
            snapshot: Rc::new(move || StepperAccessSnapshot {
                value: (!snap_logic.mixed()).then(|| snap_logic.value_get()),
                minimum: Some(snap_logic.min()),
                maximum: Some(snap_logic.max()),
                step: snap_logic.step(),
                disabled: snap_logic.disabled(),
            }),
            on_increment: Rc::new(move || inc_logic.step_by(1.0)),
            on_decrement: Rc::new(move || dec_logic.step_by(-1.0)),
            on_set_numeric: Rc::new(move |number| set_logic.set(number)),
        })
    }
}

/// Updatable configuration held by [`Logic`] so parent re-renders can swap bindings, bounds, and
/// formatting without remounting the inner text field or losing typed input.
struct LogicConfig {
    value: NumericValue,
    min: Prop<f64>,
    max: Prop<f64>,
    step: Prop<f64>,
    decimals: Prop<i32>,
    format: Option<Format>,
    parse: Option<Parse>,
    live: Prop<bool>,
    mixed: Prop<bool>,
    shows_buttons: Prop<bool>,
    scrubs: Prop<bool>,
    environment: EnvironmentValues,
}

impl LogicConfig {
    fn new(input: &NumberInput, environment: EnvironmentValues) -> Self {
        Self {
            value: input.value,
            min: input.min.clone(),
            max: input.max.clone(),
            step: input.step.clone(),
            decimals: input.decimals.clone(),
            format: input.format.clone(),
            parse: input.parse.clone(),
            live: input.live.clone(),
            mixed: input.mixed.clone(),
            shows_buttons: input.shows_buttons.clone(),
            scrubs: input.scrubs.clone(),
            environment,
        }
    }
}

/// What a number input does, apart from how it looks.
struct Logic {
    integer: bool,
    config: RefCell<LogicConfig>,
    version: State<u64>,
    /// The text being edited; while the field is not, it follows the number.
    text: State<String>,
    /// Typed since the number was last shown.
    dirty: Cell<bool>,
}

impl Logic {
    fn new(input: &NumberInput, environment: EnvironmentValues) -> Self {
        Self {
            integer: input.integer,
            config: RefCell::new(LogicConfig::new(input, environment)),
            version: State::new(0),
            text: State::new(String::new()),
            dirty: Cell::new(false),
        }
    }

    fn value_get(&self) -> f64 {
        self.version.get();

        let value = self.config.borrow().value;

        value.get()
    }

    fn value_set(&self, number: f64) {
        let value = self.config.borrow().value;

        value.set(number);
    }

    fn disabled(&self) -> bool {
        self.version.get();

        let environment = self.config.borrow().environment.clone();

        environment.get::<DisabledKey>()
    }

    fn shows_buttons(&self) -> bool {
        self.version.get();

        let (prop, environment) = {
            let config = self.config.borrow();

            (config.shows_buttons.clone(), config.environment.clone())
        };

        prop.get(&environment)
    }

    fn scrubs(&self) -> bool {
        self.version.get();

        let (prop, environment) = {
            let config = self.config.borrow();

            (config.scrubs.clone(), config.environment.clone())
        };

        prop.get(&environment)
    }

    fn live(&self) -> bool {
        self.version.get();

        let (prop, environment) = {
            let config = self.config.borrow();

            (config.live.clone(), config.environment.clone())
        };

        prop.get(&environment)
    }

    fn mixed(&self) -> bool {
        self.version.get();

        let (prop, environment) = {
            let config = self.config.borrow();

            (config.mixed.clone(), config.environment.clone())
        };

        prop.get(&environment)
    }

    fn min(&self) -> f64 {
        self.version.get();

        let (prop, environment) = {
            let config = self.config.borrow();

            (config.min.clone(), config.environment.clone())
        };
        let min = prop.get(&environment);

        if min.is_nan() { f64::NEG_INFINITY } else { min }
    }

    fn max(&self) -> f64 {
        self.version.get();

        let (prop, environment) = {
            let config = self.config.borrow();

            (config.max.clone(), config.environment.clone())
        };
        let max = prop.get(&environment);

        if max.is_nan() {
            f64::INFINITY
        } else {
            max.max(self.min())
        }
    }

    /// Effective `(min, max)` bounds, narrowed to whole numbers in integer mode.
    fn effective_bounds(&self) -> (f64, f64) {
        let (min, max) = (self.min(), self.max());

        if !self.integer {
            return (min, max);
        }

        let (min, max) = (min.ceil(), max.floor());

        if min > max { (max, min) } else { (min, max) }
    }

    /// What a step is: strictly positive and finite, defaulting to 1 (and at least 1 in integer mode).
    fn step(&self) -> f64 {
        self.version.get();

        let (prop, environment) = {
            let config = self.config.borrow();

            (config.step.clone(), config.environment.clone())
        };
        let step = prop.get(&environment);
        let step = if step.is_finite() && step > 0.0 {
            step
        } else {
            1.0
        };

        if self.integer {
            step.round().max(1.0)
        } else {
            step
        }
    }

    /// The number held in range, and whole for a whole number, which is in range too: the range is
    /// narrowed to the whole numbers it holds, as from 2.6 down to 2.
    fn clamped(&self, value: f64) -> f64 {
        let (min, max) = self.effective_bounds();

        if self.integer {
            value.round().clamp(min, max)
        } else {
            value.clamp(min, max)
        }
    }

    fn format(&self, value: f64) -> String {
        self.version.get();

        let (format, decimals_prop, environment) = {
            let config = self.config.borrow();

            (
                config.format.clone(),
                config.decimals.clone(),
                config.environment.clone(),
            )
        };

        if let Some(format) = format {
            return format(value);
        }

        let decimals = if self.integer {
            Some(0)
        } else {
            usize::try_from(decimals_prop.get(&environment))
                .ok()
                .map(|decimals| decimals.min(MOST_DIGITS))
        };

        default_format(value, decimals)
    }

    /// The text of the number, or none where there is not one number.
    fn shown(&self) -> String {
        if self.mixed() {
            String::new()
        } else {
            self.format(self.value_get())
        }
    }

    fn parse(&self, text: &str) -> Option<f64> {
        let parse = self.config.borrow().parse.clone();
        let parsed = match parse {
            Some(parse) => parse(text),
            None => default_parse(text),
        };

        parsed.filter(|value| value.is_finite())
    }

    /// The text follows the number while the field is not focused, and the typing is applied when it
    /// is left.
    fn follow_value(self: &Rc<Self>, focused: State<bool>) {
        let logic = self.clone();
        let focus = focused;

        effect(move || {
            let shown = logic.shown();

            if !untrack(|| focus.get()) {
                logic.text.set(shown);
            }
        });

        let logic = self.clone();

        effect(move || {
            if !focused.get() {
                logic.commit();
            }
        });
    }

    /// Typing applies: a number is written, in range; text that is not a number is dropped. The text
    /// shows the number either way.
    fn commit(&self) {
        untrack(|| {
            if self.dirty.replace(false)
                && let Some(typed) = self.parse(&self.text.get())
            {
                self.value_set(self.clamped(typed));
            }

            self.text.set(self.shown());
        });
    }

    fn set(&self, value: f64) {
        if !value.is_finite() {
            return;
        }

        untrack(|| {
            let clamped = self.clamped(value);

            if clamped.is_finite() {
                self.value_set(clamped);
            }

            self.dirty.set(false);
            self.text.set(self.shown());
        });
    }

    /// Steps from what is typed, if it is a number, and else from the number, if there is one.
    fn step_by(&self, steps: f64) {
        untrack(|| {
            let typed = self
                .dirty
                .get()
                .then(|| self.parse(&self.text.get()))
                .flatten();
            let Some(base) = typed.or_else(|| (!self.mixed()).then(|| self.value_get())) else {
                return;
            };
            let next = base + steps * self.step();

            if next.is_finite() {
                self.set(next);
            }
        });
    }

    /// Up and Down step, and Shift makes it ten steps; the field does not see them.
    fn step_key(&self, event: &KeyEvent) -> bool {
        if event.kind != KeyKind::Down || !matches!(event.key, Key::Up | Key::Down) {
            return false;
        }

        let steps = if event.modifiers.shift { 10.0 } else { 1.0 };

        self.step_by(if event.key == Key::Up { steps } else { -steps });

        true
    }

    /// The text as a binding: typing holds it and, if live, applies a valid number in range at once.
    fn text_binding(self: &Rc<Self>) -> Binding<String> {
        let (read, write) = (self.clone(), self.clone());

        Binding::new(
            move || read.text.get(),
            move |typed| {
                write.dirty.set(true);

                let live = untrack(|| write.live());

                if live && let Some(number) = write.parse(&typed) {
                    let number = if write.integer {
                        number.round()
                    } else {
                        number
                    };

                    if number >= untrack(|| write.min()) && number <= untrack(|| write.max()) {
                        write.value_set(number);
                    }
                }

                write.text.set(typed);
            },
        )
    }
}

/// A transparent area over the field, while it is not being edited: a press that moves sideways
/// scrubs the number, and one that does not edits it.
struct ScrubArea {
    logic: Rc<Logic>,
    focused: State<bool>,
}

impl ScrubArea {
    fn view(logic: Rc<Logic>, focused: State<bool>) -> View {
        let shown = {
            let (logic, focused) = (logic.clone(), focused);

            Prop::from_fn(move || logic.scrubs() && !logic.mixed() && !focused.get())
        };

        when(shown, View::new(Self { logic, focused }))
    }
}

impl ViewNode for ScrubArea {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let handler: HandlerRef = Rc::new(RefCell::new(ScrubHandler {
            logic: self.logic.clone(),
            focused: self.focused,
            pressed: false,
            scrubbing: false,
            start_x: 0.0,
            start_y: 0.0,
            start_value: 0.0,
        }));

        let id = context.tree().insert(ScrubElement {
            binding: EventBinding {
                handler,
                enabled: !untrack(|| context.environment().get::<DisabledKey>()),
                filtered: true,
                environment: context.environment().clone(),
            },
        });

        context.bind_as(
            id,
            "enabled",
            Prop::from_environment(|environment: &EnvironmentValues| {
                !environment.get::<DisabledKey>()
            }),
            |element: &mut ScrubElement, enabled| {
                element.binding.enabled = enabled;

                crate::tree::Change::None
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
            .and_then(|old| old.downcast_ref::<ScrubArea>())
            .is_none()
        {
            return false;
        }

        let environment = context.environment().clone();
        let mut handler: Option<HandlerRef> = None;

        context.tree().update_kind::<ScrubElement>(id, |element| {
            element.binding.environment = environment.clone();
            handler = Some(element.binding.handler.clone());

            crate::tree::Change::None
        });

        let Some(handler) = handler else {
            return false;
        };

        let fresh = ScrubHandler {
            logic: self.logic.clone(),
            focused: self.focused,
            pressed: false,
            scrubbing: false,
            start_x: 0.0,
            start_y: 0.0,
            start_value: 0.0,
        };

        if !handler.borrow_mut().update_from(&fresh) {
            return false;
        }

        context.rebind::<ScrubElement, bool>(
            id,
            "enabled",
            Prop::from_environment(|environment: &EnvironmentValues| {
                !environment.get::<DisabledKey>()
            }),
        )
    }
}

/// The element of the scrub area: it takes the room it is offered, draws nothing and is hit all over.
struct ScrubElement {
    binding: EventBinding,
}

impl ElementKind for ScrubElement {
    fn name(&self) -> &'static str {
        "Scrub"
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        Size::new(
            proposal.width.filter(|w| w.is_finite()).unwrap_or(0.0),
            proposal.height.filter(|h| h.is_finite()).unwrap_or(0.0),
        )
    }

    fn paint(&mut self, _: &mut Layout<'_>, _: ElementId, _: &mut DisplayList) {}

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

struct ScrubHandler {
    logic: Rc<Logic>,
    focused: State<bool>,
    pressed: bool,
    scrubbing: bool,
    start_x: f32,
    start_y: f32,
    start_value: f64,
}

impl EventHandler for ScrubHandler {
    fn pointer(&mut self, event: &PointerEvent, _: Rect) -> EventResult {
        if event.button != PointerButton::Left && event.kind != PointerKind::Cancel {
            return EventResult::NONE;
        }

        // A number input that cannot be changed cannot be scrubbed, or edited by a click.
        if event.kind != PointerKind::Cancel && untrack(|| self.logic.disabled()) {
            self.pressed = false;
            self.scrubbing = false;

            return EventResult::NONE;
        }

        match event.kind {
            PointerKind::Down => {
                self.pressed = true;
                self.scrubbing = false;
                self.start_x = event.location.x;
                self.start_y = event.window_location.y;

                EventResult {
                    consumed: true,
                    redraw: false,
                    cancellable: event.source == PointerSource::Touch,
                }
            }
            PointerKind::Move => {
                if !self.pressed {
                    return EventResult::NONE;
                }

                let dx = event.location.x - self.start_x;
                let dy = event.window_location.y - self.start_y;

                if !self.scrubbing
                    && (dx.abs() < SCRUB_SLOP
                        || (event.source == PointerSource::Touch && dx.abs() < dy.abs()))
                {
                    return EventResult {
                        consumed: true,
                        redraw: false,
                        cancellable: event.source == PointerSource::Touch,
                    };
                }

                if !std::mem::replace(&mut self.scrubbing, true) {
                    self.start_value = untrack(|| self.logic.value_get());
                }

                let steps = f64::from((dx / POINTS_PER_STEP).round());

                self.logic
                    .set(self.start_value + steps * untrack(|| self.logic.step()));

                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            PointerKind::Up => {
                if std::mem::take(&mut self.pressed) && !self.scrubbing {
                    // A click edits: the field takes focus.
                    self.focused.set(true);
                }

                self.scrubbing = false;

                EventResult {
                    consumed: true,
                    redraw: true,
                    cancellable: false,
                }
            }
            PointerKind::Cancel => {
                self.pressed = false;
                self.scrubbing = false;

                EventResult::NONE
            }
            PointerKind::Hover => EventResult::NONE,
        }
    }

    fn pointer_style(&self, _: Point) -> PointerStyle {
        if untrack(|| self.logic.disabled()) {
            PointerStyle::Automatic
        } else {
            PointerStyle::ResizeHorizontal
        }
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.logic = other.logic.clone();
        self.focused = other.focused;

        true
    }
}

/// An arrow of a number input, which is lit while the pointer is over it and more while it is pressed.
struct ArrowButtonStyle;

impl ButtonStyle for ArrowButtonStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let state = button.clone();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            let outline = environment.color(ThemeColor::Outline);

            ShapeStyle::Color(if !state.is_enabled() {
                Color::CLEAR
            } else if state.is_pressed() {
                outline
            } else if state.is_hovered() {
                outline.with_opacity(
                    environment.token_opacity("classic.opacity.hover.number_input.arrow"),
                )
            } else {
                Color::CLEAR
            })
        });
        let padding = EdgeInsets::symmetric(
            length_here("classic.padding.number_input.arrow_button.x"),
            length_here("classic.padding.number_input.arrow_button.y"),
        );

        button.label().padding_insets(padding).background_in(
            fill,
            Shape::rounded_rectangle(length_here("classic.radius.number_input.arrow_highlight")),
        )
    }
}

/// A chevron that points up or down in a square of `size` points, in the colour that arrows are:
/// secondary, and tertiary while the arrow is disabled.
fn chevron(up: bool, size: f32) -> View {
    let shape = Shape::custom(
        move |frame: Rect| {
            let unit = frame.width / 9.0;
            let at = |x: f32, y: f32| Point::new(frame.x + x * unit, frame.y + y * unit);
            let mut path = Path::new();

            if up {
                path.move_to(at(0.5, 6.35));
                path.line_to(at(4.5, 1.1));
                path.line_to(at(8.5, 6.35));
            } else {
                path.move_to(at(0.5, 1.67));
                path.line_to(at(4.5, 6.92));
                path.line_to(at(8.5, 1.67));
            }

            path
        },
        FillRule::NonZero,
    );

    shape
        .stroke_styled(
            Prop::from_environment(|environment: &EnvironmentValues| {
                environment.color(if environment.get::<DisabledKey>() {
                    ThemeColor::Tertiary
                } else {
                    ThemeColor::Secondary
                })
            }),
            StrokeStyle {
                width: 1.5,
                cap: LineCap::Round,
                join: LineJoin::Round,
                ..StrokeStyle::default()
            },
        )
        .into_view()
        .frame(size, size)
}

/// The field, then the two arrows stacked at its end, when they are shown.
fn number_row(input: &NumberInputConfiguration, arrow_size: f32) -> View {
    let arrow = |up: bool, can: Rc<dyn Fn() -> bool>, step: Rc<dyn Fn()>| {
        Button::new(chevron(up, arrow_size), move || step())
            .style(ArrowButtonStyle)
            .disabled(Prop::from_environment(move |environment| {
                environment.get::<DisabledKey>() || !can()
            }))
    };
    let arrows = VStack::new()
        .spacing(length_here("classic.spacing.number_input.arrows"))
        .child(arrow(
            true,
            input.can_increment.clone(),
            input.increment.clone(),
        ))
        .child(arrow(
            false,
            input.can_decrement.clone(),
            input.decrement.clone(),
        ));
    let shows = input.shows_buttons.clone();

    HStack::new()
        .spacing(length_here("classic.spacing.number_input.field_arrows"))
        .child(input.field())
        .child(when(Prop::from_fn(move || shows()), arrows))
        .into_view()
}

/// A box of the raised surface with the field and the arrows in it, and an outline that is the tint
/// while the field is being edited; faint while disabled. The sizes are the tokens
/// `classic.*.number_input*`.
#[derive(Clone, Default)]
pub struct BoxNumberInputStyle {
    background: Option<Prop<Color>>,
    border: Option<Prop<Color>>,
    focused_border: Option<Prop<Color>>,
    border_width: Option<f32>,
    corner_radius: Option<f32>,
    padding: Option<EdgeInsets>,
    arrow_size: Option<f32>,
}

#[crate::dot_helpers]
impl BoxNumberInputStyle {
    pub fn new() -> Self {
        Self::default()
    }

    /// The colour of the box, instead of the raised surface.
    pub fn background(mut self, color: impl IntoProp<Color>) -> Self {
        self.background = Some(color.into_prop());

        self
    }

    /// The colour of the outline, instead of the outline of the theme.
    pub fn border(mut self, color: impl IntoProp<Color>) -> Self {
        self.border = Some(color.into_prop());

        self
    }

    /// The colour of the outline while the field has focus, instead of the tint.
    pub fn focused_border(mut self, color: impl IntoProp<Color>) -> Self {
        self.focused_border = Some(color.into_prop());

        self
    }

    /// The width of the outline.
    pub fn border_width(mut self, width: impl Number) -> Self {
        self.border_width = Some(width.to_f32());

        self
    }

    /// The radius of the corners of the box.
    pub fn corner_radius(mut self, radius: impl Number) -> Self {
        self.corner_radius = Some(radius.to_f32());

        self
    }

    /// The room around the number and the arrows.
    pub fn padding(mut self, padding: EdgeInsets) -> Self {
        self.padding = Some(padding);

        self
    }

    /// The size of the icons of the arrows.
    pub fn arrow_size(mut self, size: impl Number) -> Self {
        self.arrow_size = Some(size.to_f32());

        self
    }
}

impl NumberInputStyle for BoxNumberInputStyle {
    fn make_body(&self, input: NumberInputConfiguration) -> View {
        let radius = self
            .corner_radius
            .unwrap_or_else(|| length_here("classic.radius.number_input"));
        let padding = self.padding.unwrap_or_else(|| {
            EdgeInsets::symmetric(
                length_here("classic.padding.number_input.x"),
                length_here("classic.padding.number_input.y"),
            )
        });
        let arrow_size = self
            .arrow_size
            .unwrap_or_else(|| length_here("classic.size.number_input.arrow_icon"));
        let border_width = self
            .border_width
            .unwrap_or_else(|| length_here("classic.border.number_input"));
        let (background, border, focused_border) = (
            self.background.clone(),
            self.border.clone(),
            self.focused_border.clone(),
        );

        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(match &background {
                Some(color) => color.get(environment),
                None => environment.color(ThemeColor::SurfaceRaised),
            })
        });

        let state = input.clone();
        let outline = Prop::from_environment(move |environment: &EnvironmentValues| {
            if !state.is_focused() {
                return match &border {
                    Some(color) => color.get(environment),
                    None => environment.color(ThemeColor::Outline),
                };
            }

            match &focused_border {
                Some(color) => color.get(environment),
                None => environment.get::<TintKey>(),
            }
        });

        let state = input.clone();
        let faint = Prop::from_environment(move |environment: &EnvironmentValues| {
            if state.is_enabled() {
                1.0
            } else {
                environment.token_opacity("classic.opacity.disabled.number_input")
            }
        });

        number_row(&input, arrow_size)
            .padding_insets(padding)
            .background_in(fill, Shape::rounded_rectangle(radius))
            .overlay(Shape::rounded_rectangle(radius).stroke_border(outline, border_width))
            .opacity(faint)
    }
}

/// The field and the arrows, with no box.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainNumberInputStyle;

impl NumberInputStyle for PlainNumberInputStyle {
    fn make_body(&self, input: NumberInputConfiguration) -> View {
        number_row(&input, length_here("classic.size.number_input.arrow_icon"))
    }
}
