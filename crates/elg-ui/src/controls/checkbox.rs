//! The check box: a box that is checked, empty or mixed. A style draws it; the default is a box.

use crate::controls::button::{IntoLabel, over};
use crate::controls::control::{
    ControlMotion, ControlOptions, ControlState, IntoBinding, label_color, length_here,
    lower_control, update_control,
};
use crate::environment::EnvironmentValues;
use crate::environment::prop::Number;
use crate::environment::prop::{IntoProp, Prop};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::shapes::Shape;
use crate::layout::modifiers::ViewExt;
use crate::stacks::HStack;
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::font::FontExt;
use crate::tree::ElementId;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::Animation;
use elg_geometry::{FillRule, LineCap, LineJoin, Path, Point, Rect, StrokeStyle};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Binding, State, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct CheckboxShared {
    is_checked: Cell<Binding<bool>>,
    is_mixed: RefCell<Prop<bool>>,
    environment: RefCell<EnvironmentValues>,
    version: State<u64>,
    label_slot: Option<ViewSlot>,
    animation: Option<Animation>,
    button_id: Cell<Option<ElementId>>,
}

impl CheckboxShared {
    fn checked_now(&self) -> bool {
        self.version.get();
        self.is_checked.get().get()
    }

    fn mixed_now(&self) -> bool {
        self.version.get();

        let (mixed, environment) = (
            self.is_mixed.borrow().clone(),
            self.environment.borrow().clone(),
        );

        mixed.get(&environment)
    }

    fn flip(&self) {
        let is_checked = self.is_checked.get();
        let (mixed, environment) = (
            self.is_mixed.borrow().clone(),
            self.environment.borrow().clone(),
        );

        flip(is_checked, &mixed, &environment, self.animation.as_ref());
    }
}

/// What a [`CheckboxStyle`] draws a check box from: its label, whether it is checked or mixed, and
/// its state. The reads are tracked, so use them in reactive arguments; the body of a style is
/// made once.
#[derive(Clone)]
pub struct CheckboxConfiguration {
    shared: Rc<CheckboxShared>,
    state: ControlState,
}

impl CheckboxConfiguration {
    /// What the check box shows beside the box; none for a check box without a label.
    pub fn label(&self) -> Option<View> {
        self.shared.label_slot.as_ref().map(ViewSlot::view)
    }

    pub fn is_checked(&self) -> bool {
        self.shared.checked_now()
    }

    /// Some of what it stands for is checked.
    pub fn is_mixed(&self) -> bool {
        self.shared.mixed_now()
    }

    /// Flips it, with the animation of the style: a box that is mixed becomes checked.
    pub fn toggle(&self) {
        self.shared.flip();
    }

    /// Pressed, with the pointer still over it.
    pub fn is_pressed(&self) -> bool {
        self.state.pressed.get()
    }

    pub fn is_hovered(&self) -> bool {
        self.state.hovered.get()
    }

    /// False inside `.disabled(true)`.
    pub fn is_enabled(&self) -> bool {
        (self.state.enabled)()
    }

    /// Has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.state.focused.get()
    }
}

/// How a check box looks. The check box handles the pointer, keys and focus itself; the style only
/// draws.
pub trait CheckboxStyle: 'static {
    /// The appearance of a check box, made once for it, where the environment of the check box is
    /// current.
    fn make_body(&self, checkbox: CheckboxConfiguration) -> View;

    /// What a flip by the user animates with: the marks fade, the colours change. Smooth over 0.3
    /// seconds unless it says otherwise; none changes at once. A change that the app makes to what
    /// the check box is bound to is not animated, unless it is made in an animation of the app.
    fn animation(&self) -> Option<Animation> {
        Some(Animation::smooth(0.3))
    }
}

/// Flips `is_checked`, in `animation` if there is one: a box that is mixed becomes checked.
fn flip(
    is_checked: Binding<bool>,
    mixed: &Prop<bool>,
    environment: &EnvironmentValues,
    animation: Option<&Animation>,
) {
    let next = untrack(|| mixed.get(environment) || !is_checked.get());

    match animation {
        Some(animation) => {
            elg_animation::with_animation(animation.clone(), || is_checked.set(next))
        }
        None => is_checked.set(next),
    }
}

crate::environment::define_style_key! {
    any = AnyCheckboxStyle,
    key = CheckboxStyleKey,
    trait = CheckboxStyle,
    name = "elg.checkbox_style",
    default = BoxCheckboxStyle::new(),
    any_doc = "A style of check boxes as the environment holds it.",
    key_doc = "The style of the check boxes below, which is read when one is made.",
}

/// A box bound to a value, for choosing something, where a toggle switches something on: a click,
/// or Space or Enter with focus, checks it or unchecks it, and checks one that is mixed. Without a
/// label it is the box alone, for where a label is beside it already.
pub struct Checkbox {
    label: Option<View>,
    is_checked: Binding<bool>,
    mixed: Prop<bool>,
    style: Option<AnyCheckboxStyle>,
}

#[crate::dot_helpers]
impl Checkbox {
    pub fn new(label: impl IntoLabel, is_checked: impl IntoBinding<bool>) -> Self {
        Self {
            label: Some(label.into_label()),
            is_checked: is_checked.into_binding(),
            mixed: Prop::Value(false),
            style: None,
        }
    }

    /// Just the box.
    pub fn unlabeled(is_checked: impl IntoBinding<bool>) -> Self {
        Self {
            label: None,
            is_checked: is_checked.into_binding(),
            mixed: Prop::Value(false),
            style: None,
        }
    }

    /// Some of what it stands for is checked: it shows a dash, and checking it checks it fully.
    pub fn mixed(mut self, mixed: impl IntoProp<bool>) -> Self {
        self.mixed = mixed.into_prop();

        self
    }

    /// Overrides the style of this checkbox.
    pub fn style(mut self, style: impl CheckboxStyle) -> Self {
        self.style = Some(AnyCheckboxStyle::new(style));

        self
    }
}

impl IntoView for Checkbox {
    fn into_view(self) -> View {
        View::new(CheckboxNode {
            label: self.label,
            is_checked: self.is_checked,
            mixed: self.mixed,
            style: self.style,
        })
    }
}

struct CheckboxNode {
    label: Option<View>,
    is_checked: Binding<bool>,
    mixed: Prop<bool>,
    style: Option<AnyCheckboxStyle>,
}

impl ViewNode for CheckboxNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| environment.get::<CheckboxStyleKey>()));
        let shared = Rc::new(CheckboxShared {
            is_checked: Cell::new(self.is_checked),
            is_mixed: RefCell::new(self.mixed.clone()),
            environment: RefCell::new(environment),
            version: State::new(0),
            label_slot: self
                .label
                .as_ref()
                .map(|label| ViewSlot::new(label.clone())),
            animation: style.0.animation(),
            button_id: Cell::new(None),
        });

        let action: Rc<dyn Fn()> = {
            let shared = shared.clone();

            Rc::new(move || shared.flip())
        };
        let body_shared = shared.clone();
        let button = lower_control(context, "Checkbox", action, move |state| {
            style.0.make_body(CheckboxConfiguration {
                shared: body_shared,
                state,
            })
        });

        shared.button_id.set(Some(button));

        let access_shared = shared.clone();
        let id = crate::accessibility::wrap_element(
            context,
            button,
            crate::accessibility::AccessibilitySpec {
                role: Some(crate::accessibility::AccessRole::Checkbox),
                toggled: Some(Rc::new(move || {
                    use crate::accessibility::ToggleState;

                    Some(if access_shared.mixed_now() {
                        ToggleState::Mixed
                    } else if access_shared.checked_now() {
                        ToggleState::On
                    } else {
                        ToggleState::Off
                    })
                })),
                ..Default::default()
            },
        );

        context.tree().keep_binding(id, "checkbox_shared", shared);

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
            .and_then(|old| old.downcast_ref::<CheckboxNode>())
        else {
            return false;
        };

        if self.label.is_some() != old.label.is_some() {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "checkbox_shared")
            .and_then(|entry| entry.downcast::<CheckboxShared>().ok())
        else {
            return false;
        };

        let Some(button_id) = shared.button_id.get() else {
            return false;
        };

        shared.is_checked.set(self.is_checked);
        *shared.is_mixed.borrow_mut() = self.mixed.clone();
        *shared.environment.borrow_mut() = context.environment().clone();

        let action: Rc<dyn Fn()> = {
            let shared = shared.clone();

            Rc::new(move || shared.flip())
        };

        if !update_control(
            context,
            button_id,
            "Checkbox",
            action,
            ControlOptions::default(),
        ) {
            return false;
        }

        if let (Some(slot), Some(label)) = (&shared.label_slot, &self.label) {
            slot.update(label);
        }

        shared.version.set(shared.version.peek() + 1);

        true
    }
}

/// A rounded box that is filled in the tint with a check mark while checked, and with a dash while
/// mixed. The sizes are the tokens `classic.size.checkbox.*`, `classic.radius.checkbox`,
/// `classic.border.checkbox` and `classic.spacing.checkbox.label`, unless given.
#[derive(Clone, Default)]
pub struct BoxCheckboxStyle {
    size: Option<f32>,
    corner_radius: Option<f32>,
    fill: Option<Prop<Color>>,
    empty: Option<Prop<Color>>,
    border: Option<Prop<Color>>,
    border_width: Option<f32>,
    mark: Option<Prop<Color>>,
    spacing: Option<f32>,
    check: Option<View>,
    dash: Option<View>,
    /// How a flip by the user changes the box: smooth, over 0.3 seconds, unless said otherwise.
    motion: ControlMotion,
}

#[crate::dot_helpers]
impl BoxCheckboxStyle {
    pub fn new() -> Self {
        Self::default()
    }

    /// The width and height of the box.
    pub fn size(mut self, size: impl Number) -> Self {
        let size = size.to_f32();
        self.size = Some(size);

        self
    }

    pub fn corner_radius(mut self, radius: impl Number) -> Self {
        let radius = radius.to_f32();
        self.corner_radius = Some(radius);

        self
    }

    /// The colour of the box while checked or mixed, instead of the tint.
    pub fn fill(mut self, color: impl IntoProp<Color>) -> Self {
        self.fill = Some(color.into_prop());

        self
    }

    /// The colour of the box while unchecked, instead of the raised surface of the theme.
    pub fn empty(mut self, color: impl IntoProp<Color>) -> Self {
        self.empty = Some(color.into_prop());

        self
    }

    /// The colour of the border while unchecked, instead of the outline of the theme.
    pub fn border(mut self, color: impl IntoProp<Color>) -> Self {
        self.border = Some(color.into_prop());

        self
    }

    pub fn border_width(mut self, width: impl Number) -> Self {
        let width = width.to_f32();
        self.border_width = Some(width);

        self
    }

    /// The colour of the check mark and the dash, instead of the colour on the accent.
    pub fn mark(mut self, color: impl IntoProp<Color>) -> Self {
        self.mark = Some(color.into_prop());

        self
    }

    /// The space between the box and the label.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        let spacing = spacing.to_f32();
        self.spacing = Some(spacing);

        self
    }

    /// Changes the box with `animation` when the user flips it, instead of smoothly over 0.3
    /// seconds.
    pub fn animation(mut self, animation: impl Into<Animation>) -> Self {
        let animation = animation.into();

        self.motion = ControlMotion::Animated(animation);

        self
    }

    /// Flips the box at once, with no motion.
    pub fn instant(mut self) -> Self {
        self.motion = ControlMotion::Instant;

        self
    }

    /// What is shown in the box while it is checked, instead of a check mark. It is laid out in the
    /// box, over it, and shown only while the box is checked and not mixed.
    pub fn check(mut self, view: impl IntoView) -> Self {
        self.check = Some(view.into_view());

        self
    }

    /// What is shown in the box while it is mixed, instead of a dash.
    pub fn dash(mut self, view: impl IntoView) -> Self {
        self.dash = Some(view.into_view());

        self
    }
}

/// The check mark in the frame it is given.
fn check_mark(frame: Rect) -> Path {
    let at = |x: f32, y: f32| Point::new(frame.x + frame.width * x, frame.y + frame.height * y);
    let mut path = Path::new();

    path.move_to(at(0.15, 0.55));
    path.line_to(at(0.4, 0.8));
    path.line_to(at(0.85, 0.25));

    path
}

#[crate::dot_helpers]
impl BoxCheckboxStyle {
    /// The colour of a part of the box: dim while disabled.
    fn dimmed(
        checkbox: &CheckboxConfiguration,
        environment: &EnvironmentValues,
        color: Color,
    ) -> Color {
        if checkbox.is_enabled() {
            color
        } else {
            color.with_opacity(environment.token_opacity("classic.opacity.disabled.checkbox"))
        }
    }

    fn filled(&self, environment: &EnvironmentValues) -> Color {
        match &self.fill {
            Some(fill) => fill.get(environment),
            None => environment.get::<TintKey>(),
        }
    }

    /// The fill of the box: the empty colour, or the fill while it is checked or mixed, darker
    /// while pressed.
    fn box_fill(&self, checkbox: &CheckboxConfiguration) -> Prop<ShapeStyle> {
        let (style, checkbox) = (self.clone(), checkbox.clone());

        Prop::from_environment(move |environment: &EnvironmentValues| {
            let marked = checkbox.is_checked() || checkbox.is_mixed();
            let base = if marked {
                style.filled(environment)
            } else {
                match &style.empty {
                    Some(empty) => empty.get(environment),
                    None => environment.color(ThemeColor::SurfaceRaised),
                }
            };
            let base = if checkbox.is_pressed() {
                over(
                    base,
                    environment.token_colour("classic.fill.pressed.checkbox.box"),
                )
            } else {
                base
            };

            ShapeStyle::Color(Self::dimmed(&checkbox, environment, base))
        })
    }

    /// The border of the box: the border colour while empty, and the fill while marked.
    fn box_border(&self, checkbox: &CheckboxConfiguration) -> Prop<Color> {
        let (style, checkbox) = (self.clone(), checkbox.clone());

        Prop::from_environment(move |environment: &EnvironmentValues| {
            let color = if checkbox.is_checked() || checkbox.is_mixed() {
                style.filled(environment)
            } else {
                match &style.border {
                    Some(border) => border.get(environment),
                    None => environment.color(ThemeColor::Outline),
                }
            };

            Self::dimmed(&checkbox, environment, color)
        })
    }

    fn mark_color(&self) -> Prop<Color> {
        self.mark
            .clone()
            .unwrap_or_else(|| ThemeColor::OnAccent.into_prop())
    }
}

/// The check mark of the default style: a stroke in `mark`, in a box that is `size` across.
fn default_check(size: f32, mark: Prop<Color>) -> View {
    Shape::custom(check_mark, FillRule::NonZero)
        .stroke_styled(
            mark,
            StrokeStyle {
                width: size * 0.13,
                cap: LineCap::Round,
                join: LineJoin::Round,
                ..StrokeStyle::default()
            },
        )
        .into_view()
        .frame(size * 0.72, size * 0.72)
}

/// The dash of the default style: a capsule of `thickness` in `mark`, half the box across.
fn default_dash(size: f32, thickness: f32, mark: Prop<Color>) -> View {
    Shape::capsule()
        .fill(Prop::from_environment(
            move |environment: &EnvironmentValues| ShapeStyle::Color(mark.get(environment)),
        ))
        .into_view()
        .frame(size * 0.5, thickness)
}

impl CheckboxStyle for BoxCheckboxStyle {
    fn animation(&self) -> Option<Animation> {
        self.motion.resolve(0.3)
    }

    fn make_body(&self, checkbox: CheckboxConfiguration) -> View {
        let size = self
            .size
            .unwrap_or_else(|| length_here("classic.size.checkbox.box"));
        let radius = self
            .corner_radius
            .unwrap_or_else(|| length_here("classic.radius.checkbox"));
        let border_width = self
            .border_width
            .unwrap_or_else(|| length_here("classic.border.checkbox"));
        let dash = length_here("classic.size.checkbox.dash_thickness");

        let checked = checkbox.clone();
        let check = self
            .check
            .clone()
            .unwrap_or_else(|| default_check(size, self.mark_color()))
            .opacity(Prop::from_fn(move || {
                if checked.is_checked() && !checked.is_mixed() {
                    1.0
                } else {
                    0.0
                }
            }));

        let mixed = checkbox.clone();
        let dash = self
            .dash
            .clone()
            .unwrap_or_else(|| default_dash(size, dash, self.mark_color()))
            .opacity(Prop::from_fn(
                move || if mixed.is_mixed() { 1.0 } else { 0.0 },
            ));

        let box_view = Shape::rounded_rectangle(radius)
            .fill(self.box_fill(&checkbox))
            .into_view()
            .frame(size, size)
            .overlay(
                Shape::rounded_rectangle(radius)
                    .stroke_border(self.box_border(&checkbox), border_width),
            )
            .overlay(check)
            .overlay(dash);

        let Some(label) = checkbox.label() else {
            // No label, and no space for one.
            return box_view;
        };

        let spacing = self
            .spacing
            .unwrap_or_else(|| length_here("classic.spacing.checkbox.label"));
        let label = label.foreground_style(label_color(&checkbox.state));

        HStack::new()
            .spacing(spacing)
            .child(box_view)
            .child(label)
            .into_view()
    }
}
