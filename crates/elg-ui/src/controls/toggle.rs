//! The toggle: an on and off control. A style draws it; the default is a switch.

use crate::controls::button::{IntoLabel, over};
use crate::controls::control::{
    ControlState, IntoBinding, label_color, length_here, lower_control, shadow_here,
};
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::Number;
use crate::environment::prop::{IntoProp, Prop};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::shapes::Shape;
use crate::layout::modifiers::ViewExt;
use crate::stacks::{HStack, Spacer};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::font::FontExt;
use crate::view::branch::If;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::Animation;
use elg_geometry::Alignment;
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Binding, untrack};
use std::rc::Rc;

use crate::tree::ElementId;

/// What a [`ToggleStyle`] draws a toggle from: its label, whether it is on, and its state. The reads
/// are tracked, so use them in reactive arguments; the body of a style is made once.
#[derive(Clone)]
pub struct ToggleConfiguration {
    label: Option<View>,
    is_on: Binding<bool>,
    state: ControlState,
    /// The animation of the style, that a flip is made in.
    animation: Option<Animation>,
}

impl ToggleConfiguration {
    /// What the toggle shows beside the switch; none for a toggle without a label.
    pub fn label(&self) -> Option<View> {
        self.label.clone()
    }

    pub fn is_on(&self) -> bool {
        self.is_on.get()
    }

    /// Flips it, with the animation of the style.
    pub fn toggle(&self) {
        flip(self.is_on, self.animation.as_ref());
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

/// A style of toggles as the environment holds it.
#[derive(Clone)]
pub struct AnyToggleStyle(Rc<dyn ToggleStyle>);

impl AnyToggleStyle {
    pub fn new(style: impl ToggleStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the toggles below, which is read when a toggle is made.
pub struct ToggleStyleKey;

impl EnvironmentKey for ToggleStyleKey {
    type Value = AnyToggleStyle;

    const NAME: &'static str = "elg.toggle_style";

    fn default_value(_: &EnvironmentValues) -> AnyToggleStyle {
        AnyToggleStyle::new(SwitchToggleStyle::new())
    }
}

/// The style of the toggles inside a view.
#[crate::dot_helpers]
pub trait ToggleExt: IntoView + Sized {
    fn toggle_style(self, style: impl ToggleStyle) -> View {
        self.environment::<ToggleStyleKey>(AnyToggleStyle::new(style))
    }
}

impl<V: IntoView> ToggleExt for V {}

/// An on and off control bound to a value: a click, or Space or Enter with focus, flips it. Its look
/// is the style's, a switch unless set. Without a label it is the switch alone, for where a label is
/// beside it already.
pub struct Toggle {
    label: Option<View>,
    is_on: Binding<bool>,
}

impl Toggle {
    pub fn new(label: impl IntoLabel, is_on: impl IntoBinding<bool>) -> Self {
        Self {
            label: Some(label.into_label()),
            is_on: is_on.into_binding(),
        }
    }

    /// Just the switch.
    pub fn unlabeled(is_on: impl IntoBinding<bool>) -> Self {
        Self {
            label: None,
            is_on: is_on.into_binding(),
        }
    }
}

impl IntoView for Toggle {
    fn into_view(self) -> View {
        View::new(ToggleNode {
            label: self.label,
            is_on: self.is_on,
        })
    }
}

struct ToggleNode {
    label: Option<View>,
    is_on: Binding<bool>,
}

// TODO(update): update in place (`ViewNode::update`): swap the binding and the label, and keep the switch where it is
// in its animation. Until then it is made again where its view changes.
impl ViewNode for ToggleNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = untrack(|| context.environment().get::<ToggleStyleKey>());
        let (label, is_on) = (self.label.clone(), self.is_on);
        let animation = style.0.animation();
        let flipping = animation.clone();

        let on = is_on;
        let button = lower_control(
            context,
            "Toggle",
            Rc::new(move || flip(is_on, flipping.as_ref())),
            move |state| {
                style.0.make_body(ToggleConfiguration {
                    label,
                    is_on,
                    state,
                    animation: animation.clone(),
                })
            },
        );

        crate::accessibility::wrap_element(
            context,
            button,
            crate::accessibility::AccessibilitySpec {
                role: Some(crate::accessibility::AccessRole::Toggle),
                toggled: Some(Rc::new(move || {
                    Some(if on.get() {
                        crate::accessibility::ToggleState::On
                    } else {
                        crate::accessibility::ToggleState::Off
                    })
                })),
                ..Default::default()
            },
        )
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
    motion: Motion,
}

/// How a switch changes: by an animation, or at once.
#[derive(Clone, Default)]
enum Motion {
    #[default]
    Smooth,
    Animated(Animation),
    Instant,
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

        self.motion = Motion::Animated(animation);

        self
    }

    /// Flips the switch at once, with no motion.
    pub fn instant(mut self) -> Self {
        self.motion = Motion::Instant;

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
        match &self.motion {
            Motion::Smooth => Some(Animation::smooth(0.3)),
            Motion::Animated(animation) => Some(animation.clone()),
            Motion::Instant => None,
        }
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
