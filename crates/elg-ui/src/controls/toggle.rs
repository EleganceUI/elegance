//! The toggle: an on and off control. A style draws it; the default is a switch.

use crate::controls::button::{IntoLabel, over};
use crate::controls::control::{
    ControlMotion, ControlOptions, ControlState, IntoBinding, label_color, length_here,
    lower_control, shadow_here, update_control,
};
use crate::environment::EnvironmentValues;
use crate::environment::prop::Number;
use crate::environment::prop::{IntoProp, Prop};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::shapes::Shape;
use crate::layout::modifiers::ViewExt;
use crate::stacks::{HStack, Spacer};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::font::FontExt;
use crate::view::branch::If;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::Animation;
use elg_geometry::Alignment;
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Binding, State, untrack};
use std::cell::Cell;
use std::rc::Rc;

use crate::tree::ElementId;

struct ToggleShared {
    is_on: Cell<Binding<bool>>,
    version: State<u64>,
    label_slot: Option<ViewSlot>,
    animation: Option<Animation>,
    button_id: Cell<Option<ElementId>>,
}

impl ToggleShared {
    fn on_now(&self) -> bool {
        self.version.get();
        self.is_on.get().get()
    }

    fn flip(&self) {
        flip(self.is_on.get(), self.animation.as_ref());
    }
}

/// What a [`ToggleStyle`] draws a toggle from: its label, whether it is on, and its state. The reads
/// are tracked, so use them in reactive arguments; the body of a style is made once.
#[derive(Clone)]
pub struct ToggleConfiguration {
    shared: Rc<ToggleShared>,
    state: ControlState,
}

impl ToggleConfiguration {
    /// What the toggle shows beside the switch; none for a toggle without a label.
    pub fn label(&self) -> Option<View> {
        self.shared.label_slot.as_ref().map(ViewSlot::view)
    }

    pub fn is_on(&self) -> bool {
        self.shared.on_now()
    }

    /// Flips it, with the animation of the style.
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

/// How a toggle looks. The toggle handles the pointer, keys and focus itself; the style only draws.
pub trait ToggleStyle: 'static {
    /// The appearance of a toggle, made once for it, where the environment of the toggle is
    /// current.
    fn make_body(&self, toggle: ToggleConfiguration) -> View;

    /// What a flip by the user animates with: the knob moves, the colours change. Smooth over 0.3
    /// seconds unless it says otherwise; none changes at once. A change that the app makes to what
    /// the toggle is bound to is not animated, unless it is made in an animation of the app.
    fn animation(&self) -> Option<Animation> {
        Some(Animation::smooth(0.3))
    }
}

/// Flips `is_on`, in `animation` if there is one.
fn flip(is_on: Binding<bool>, animation: Option<&Animation>) {
    let next = !is_on.get();

    match animation {
        Some(animation) => elg_animation::with_animation(animation.clone(), || is_on.set(next)),
        None => is_on.set(next),
    }
}

crate::environment::define_style_key! {
    any = AnyToggleStyle,
    key = ToggleStyleKey,
    trait = ToggleStyle,
    name = "elg.toggle_style",
    default = SwitchToggleStyle::new(),
    any_doc = "A style of toggles as the environment holds it.",
    key_doc = "The style of the toggles below, which is read when a toggle is made.",
}

/// An on and off control bound to a value: a click, or Space or Enter with focus, flips it. Its look
/// is the style's, a switch unless set. Without a label it is the switch alone, for where a label is
/// beside it already.
pub struct Toggle {
    label: Option<View>,
    is_on: Binding<bool>,
    style: Option<AnyToggleStyle>,
}

#[crate::dot_helpers]
impl Toggle {
    pub fn new(label: impl IntoLabel, is_on: impl IntoBinding<bool>) -> Self {
        Self {
            label: Some(label.into_label()),
            is_on: is_on.into_binding(),
            style: None,
        }
    }

    /// Just the switch.
    pub fn unlabeled(is_on: impl IntoBinding<bool>) -> Self {
        Self {
            label: None,
            is_on: is_on.into_binding(),
            style: None,
        }
    }

    /// Overrides the style of this toggle.
    pub fn style(mut self, style: impl ToggleStyle) -> Self {
        self.style = Some(AnyToggleStyle::new(style));

        self
    }
}

impl IntoView for Toggle {
    fn into_view(self) -> View {
        View::new(ToggleNode {
            label: self.label,
            is_on: self.is_on,
            style: self.style,
        })
    }
}

struct ToggleNode {
    label: Option<View>,
    is_on: Binding<bool>,
    style: Option<AnyToggleStyle>,
}

impl ViewNode for ToggleNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<ToggleStyleKey>()));
        let shared = Rc::new(ToggleShared {
            is_on: Cell::new(self.is_on),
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
        let button = lower_control(context, "Toggle", action, move |state| {
            style.0.make_body(ToggleConfiguration {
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
                role: Some(crate::accessibility::AccessRole::Toggle),
                toggled: Some(Rc::new(move || {
                    Some(if access_shared.on_now() {
                        crate::accessibility::ToggleState::On
                    } else {
                        crate::accessibility::ToggleState::Off
                    })
                })),
                ..Default::default()
            },
        );

        context.tree().keep_binding(id, "toggle_shared", shared);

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
            .and_then(|old| old.downcast_ref::<ToggleNode>())
        else {
            return false;
        };

        if self.label.is_some() != old.label.is_some() {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "toggle_shared")
            .and_then(|entry| entry.downcast::<ToggleShared>().ok())
        else {
            return false;
        };

        let Some(button_id) = shared.button_id.get() else {
            return false;
        };

        shared.is_on.set(self.is_on);

        let action: Rc<dyn Fn()> = {
            let shared = shared.clone();

            Rc::new(move || shared.flip())
        };

        if !update_control(
            context,
            button_id,
            "Toggle",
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

/// A capsule track with a knob that is at the leading end while off and the trailing end while on.
/// The sizes are the tokens `classic.size.switch.*`, `classic.inset.switch.knob` and
/// `classic.spacing.switch.*`, unless given.
#[derive(Clone, Default)]
pub struct SwitchToggleStyle {
    on: Option<Prop<Color>>,
    off: Option<Prop<Color>>,
    knob: Option<Prop<Color>>,
    width: Option<f32>,
    height: Option<f32>,
    knob_inset: Option<f32>,
    spacing: Option<f32>,
    fills_width: bool,
    /// How a flip by the user moves the knob and changes the colours: smooth, over 0.3 seconds,
    /// unless said otherwise.
    motion: ControlMotion,
}

#[crate::dot_helpers]
impl SwitchToggleStyle {
    pub fn new() -> Self {
        Self::default()
    }

    /// The colour of the track while on, instead of the tint.
    pub fn on(mut self, color: impl IntoProp<Color>) -> Self {
        self.on = Some(color.into_prop());

        self
    }

    /// The colour of the track while off, instead of the outline of the theme.
    pub fn off(mut self, color: impl IntoProp<Color>) -> Self {
        self.off = Some(color.into_prop());

        self
    }

    /// The colour of the knob.
    pub fn knob(mut self, color: impl IntoProp<Color>) -> Self {
        self.knob = Some(color.into_prop());

        self
    }

    pub fn width(mut self, width: impl Number) -> Self {
        let width = width.to_f32();
        self.width = Some(width);

        self
    }

    /// The height of the track; the knob is as tall, less its insets.
    pub fn height(mut self, height: impl Number) -> Self {
        let height = height.to_f32();
        self.height = Some(height);

        self
    }

    /// The space between the knob and the edge of the track.
    pub fn knob_inset(mut self, inset: impl Number) -> Self {
        let inset = inset.to_f32();
        self.knob_inset = Some(inset);

        self
    }

    /// The space between the label and the switch.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        let spacing = spacing.to_f32();
        self.spacing = Some(spacing);

        self
    }

    /// Moves the knob with `animation` when the user flips the switch, instead of smoothly over 0.3
    /// seconds.
    pub fn animation(mut self, animation: impl Into<Animation>) -> Self {
        let animation = animation.into();

        self.motion = ControlMotion::Animated(animation);

        self
    }

    /// Flips the switch at once, with no motion.
    pub fn instant(mut self) -> Self {
        self.motion = ControlMotion::Instant;

        self
    }

    /// The label at the leading edge and the switch at the trailing one, across the width offered,
    /// as in a row of settings. Otherwise it is as wide as the label and the switch.
    pub fn fills_width(mut self, fills_width: bool) -> Self {
        self.fills_width = fills_width;

        self
    }
}

#[crate::dot_helpers]
impl SwitchToggleStyle {
    /// The fill of the track: the colour for on or off, lighter while hovered, darker while pressed,
    /// and faint while disabled.
    fn track_fill(&self, toggle: &ToggleConfiguration) -> Prop<ShapeStyle> {
        let (on, off) = (self.on.clone(), self.off.clone());
        let toggle = toggle.clone();

        Prop::from_environment(move |environment: &EnvironmentValues| {
            let base = if !toggle.is_on() {
                match &off {
                    Some(off) => off.get(environment),
                    None => environment.color(ThemeColor::Outline),
                }
            } else {
                match &on {
                    Some(on) => on.get(environment),
                    None => environment.get::<TintKey>(),
                }
            };

            ShapeStyle::Color(if !toggle.is_enabled() {
                base.with_opacity(
                    environment.token_opacity("classic.opacity.disabled.switch.track"),
                )
            } else if toggle.is_pressed() {
                over(
                    base,
                    environment.token_colour("classic.fill.pressed.switch.track"),
                )
            } else if toggle.is_hovered() {
                over(
                    base,
                    environment.token_colour("classic.fill.hover.switch.track"),
                )
            } else {
                base
            })
        })
    }
}

impl ToggleStyle for SwitchToggleStyle {
    fn animation(&self) -> Option<Animation> {
        self.motion.resolve(0.3)
    }

    fn make_body(&self, toggle: ToggleConfiguration) -> View {
        let width = self
            .width
            .unwrap_or_else(|| length_here("classic.size.switch.width"));
        let height = self
            .height
            .unwrap_or_else(|| length_here("classic.size.switch.height"));
        let inset = self
            .knob_inset
            .unwrap_or_else(|| length_here("classic.inset.switch.knob"));
        let knob_size = (height - 2.0 * inset).max(0.0);
        let knob_color = self.knob.clone().unwrap_or_else(|| {
            Prop::from_environment(|environment| {
                environment.token_colour("classic.color.switch.knob")
            })
        });

        let state = toggle.clone();
        let knob = Shape::circle()
            .fill(Prop::from_environment(
                move |environment: &EnvironmentValues| {
                    ShapeStyle::Color(knob_color.get(environment))
                },
            ))
            .into_view()
            .frame(knob_size, knob_size)
            .shadow(shadow_here("classic.shadow.toggle.knob"));

        // The knob is at the leading end, and while on a spacer before it pushes it to the other:
        // placed by layout, so that a flip is a move that an animation glides.
        let row = HStack::new()
            .spacing(0.0)
            .child(If::new(Prop::from_fn(move || state.is_on()), Spacer::new()))
            .child(knob)
            .padding(inset);
        let track = Shape::capsule()
            .fill(self.track_fill(&toggle))
            .into_view()
            .frame(width, height)
            .overlay_aligned(row, Alignment::LEADING);

        let fills_width = self.fills_width;

        let Some(label) = toggle.label() else {
            // No label, and no space for one.
            return if fills_width {
                HStack::new()
                    .spacing(length_here("classic.spacing.switch.fills_width_unlabeled"))
                    .child(Spacer::new())
                    .child(track)
                    .into_view()
            } else {
                track
            };
        };

        let label = label.foreground_style(label_color(&toggle.state));
        let spacing = self
            .spacing
            .unwrap_or_else(|| length_here("classic.spacing.switch.label"));
        let row = HStack::new().spacing(spacing).child(label);

        if fills_width {
            row.child(Spacer::new()).child(track).into_view()
        } else {
            row.child(track).into_view()
        }
    }
}
