//! The push button: a control that owns the press, hover and focus, and a style that draws it.

use crate::controls::control::{
    ControlOptions, ControlState, PressAction, lower_control, update_control,
};
use crate::environment::prop::IntoProp;
use crate::environment::prop::Prop;
use crate::environment::{Environment, EnvironmentValues};
use crate::events::{PressEvent, callback};
use crate::ext::BasicView;
use crate::ext::{LayoutExt, StyleExt, TextExt};
use crate::graphics::shapes::Shape;
use crate::styles::theme::{ColorSchemeKey, ThemeColor, TintKey};
use crate::styles::tokens::TokensKey;
use crate::text::Text;
use crate::text::font::{Font, FontKey, Weight};
use crate::tree::ElementId;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::EdgeInsets;
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{State, untrack};
use std::rc::Rc;

/// What a [`ButtonStyle`] draws a button from: its label, and its state. The state reads are
/// tracked, so use them in reactive arguments; the body of a style is made once.
#[derive(Clone)]
pub struct ButtonConfiguration {
    label: View,
    state: ControlState,
}

impl ButtonConfiguration {
    /// What the button shows.
    pub fn label(&self) -> View {
        self.label.clone()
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

/// How a button looks. The button handles the pointer, keys and focus itself; the style only draws.
pub trait ButtonStyle: 'static {
    /// The appearance of a button, made once for it, where the environment of the button is
    /// current.
    fn make_body(&self, button: ButtonConfiguration) -> View;
}

crate::environment::define_style_key! {
    any = AnyButtonStyle,
    key = ButtonStyleKey,
    trait = ButtonStyle,
    name = "elg.button_style",
    default = ProminentButtonStyle,
    any_doc = "A style of buttons as the environment holds it.",
    key_doc = "The style of the buttons below, which is read when a button is made.",
}

/// What can stand for a button's label: a title, which is a text, or any view.
pub trait IntoLabel {
    fn into_label(self) -> View;
}

impl IntoLabel for &str {
    fn into_label(self) -> View {
        Text::new(self).into_view()
    }
}

impl IntoLabel for &String {
    fn into_label(self) -> View {
        Text::new(self).into_view()
    }
}

impl IntoLabel for String {
    fn into_label(self) -> View {
        Text::new(self).into_view()
    }
}

impl IntoLabel for Prop<String> {
    fn into_label(self) -> View {
        Text::new(self).into_view()
    }
}

impl IntoLabel for State<String> {
    fn into_label(self) -> View {
        Text::new(self).into_view()
    }
}

impl<V: IntoView> IntoLabel for V {
    fn into_label(self) -> View {
        self.into_view()
    }
}

/// A push button: a label that runs an action when it is clicked, or activated with Space or Enter
/// while it has focus. Its look comes from the style of the environment, which is [`ProminentButtonStyle`]
/// unless set.
pub struct Button {
    label: View,
    action: PressAction,
    style: Option<AnyButtonStyle>,
}

impl Default for Button {
    /// A button with no label that does nothing: `label`, `title` and `action` give it both.
    fn default() -> Self {
        Self::new(View::empty(), || {})
    }
}

#[crate::dot_helpers]
impl Button {
    pub fn new(label: impl IntoLabel, action: impl FnMut() + 'static) -> Self {
        Self {
            label: label.into_label(),
            action: pressed(action),
            style: None,
        }
    }

    /// What it does when it is clicked.
    pub fn action(mut self, action: impl FnMut() + 'static) -> Self {
        self.action = pressed(action);

        self
    }

    /// What it does when it is clicked, told how it was: with the pointer or a key, with which modifiers, and how many
    /// presses came one right after the other. In place of [`action`](Self::action).
    ///
    /// ```ignore
    /// // Two quick presses do not also answer what the first one asked.
    /// Button::default().label("Delete").on_press(|press| {
    ///     if press.count == 1 {
    ///         delete();
    ///     }
    /// })
    /// ```
    pub fn on_press(mut self, action: impl FnMut(&PressEvent) + 'static) -> Self {
        self.action = callback::action_with(action);

        self
    }

    /// What it shows: a title or a view.
    pub fn label(mut self, label: impl IntoLabel) -> Self {
        self.label = label.into_label();

        self
    }

    /// A title, static or reactive.
    pub fn title(mut self, title: impl IntoProp<String>) -> Self {
        self.label = Text::new(title.into_prop()).into_view();

        self
    }

    /// Overrides the style of this button.
    pub fn style(mut self, style: impl ButtonStyle) -> Self {
        self.style = Some(AnyButtonStyle::new(style));

        self
    }
}

/// The action of a button that need not know how it was pressed.
fn pressed(mut action: impl FnMut() + 'static) -> PressAction {
    callback::action_with(move |_: &PressEvent| action())
}

impl IntoView for Button {
    fn into_view(self) -> View {
        View::new(ButtonNode {
            label: self.label,
            action: self.action,
            style: self.style,
        })
    }
}

impl BasicView for Button {}

struct ButtonNode {
    label: View,
    action: PressAction,
    style: Option<AnyButtonStyle>,
}

impl ViewNode for ButtonNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let label_slot = ViewSlot::new(self.label.clone());
        let label = label_slot.view();
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<ButtonStyleKey>()));

        // The style is chosen when the button is made, and it draws where the environment of the
        // button is current.
        let id = lower_control(context, "Button", self.action.clone(), move |state| {
            style.0.make_body(ButtonConfiguration { label, state })
        });

        context
            .tree()
            .keep_binding(id, "button_label", Rc::new(label_slot));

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
            .and_then(|old| old.downcast_ref::<ButtonNode>())
            .is_none()
        {
            return false;
        }

        let Some(label_slot) = context
            .tree()
            .binding(id, "button_label")
            .and_then(|entry| entry.downcast::<ViewSlot>().ok())
        else {
            return false;
        };

        if !update_control(
            context,
            id,
            "Button",
            self.action.clone(),
            ControlOptions::default(),
        ) {
            return false;
        }

        label_slot.update(&self.label);

        true
    }
}

/// Src-over of `top` on `base`, in straight alpha.
pub(crate) fn over(base: Color, top: Color) -> Color {
    let alpha = top.a + base.a * (1.0 - top.a);

    if alpha <= 0.0 {
        return Color::new(0.0, 0.0, 0.0, 0.0);
    }

    let mix = |t: f32, b: f32| (t * top.a + b * base.a * (1.0 - top.a)) / alpha;

    Color::new(
        mix(top.r, base.r),
        mix(top.g, base.g),
        mix(top.b, base.b),
        alpha,
    )
}

/// The label in the font of the environment at the weight of button labels.
fn label_font() -> Prop<Font> {
    Prop::from_environment(|environment| {
        environment.get::<FontKey>().weight(Weight::new(
            environment.token_font_weight("classic.font.button.label.weight"),
        ))
    })
}

/// The space around the label.
fn padding() -> Prop<EdgeInsets> {
    Prop::from_environment(|environment| {
        EdgeInsets::symmetric(
            environment.token_length("classic.padding.button.x"),
            environment.token_length("classic.padding.button.y"),
        )
    })
}

/// The corner radius of the button's shape, read as the button is made.
fn radius() -> f32 {
    let tokens = Environment::<TokensKey>::new().get();

    tokens.length(
        "classic.radius.button",
        Environment::<ColorSchemeKey>::new().get(),
    )
}

/// Filled with the tint, the label in the colour on it: the default.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProminentButtonStyle;

impl ButtonStyle for ProminentButtonStyle {
    /// The label semibold, padded, on a rounded rectangle in the tint: lighter while hovered,
    /// darker while pressed, faint while disabled.
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let label = button.label();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            let base = environment.get::<TintKey>();

            ShapeStyle::Color(if !button.is_enabled() {
                base.with_opacity(
                    environment.token_opacity("classic.opacity.disabled.button.prominent"),
                )
            } else if button.is_pressed() {
                over(
                    base,
                    environment.token_colour("classic.fill.pressed.button.prominent"),
                )
            } else if button.is_hovered() {
                over(
                    base,
                    environment.token_colour("classic.fill.hover.button.prominent"),
                )
            } else {
                base
            })
        });
        label
            .font(label_font())
            .foreground_style(ThemeColor::OnAccent)
            .padding_insets(padding())
            .background_in(fill, Shape::rounded_rectangle(radius()))
    }
}

/// A raised surface with an outline, the label in the tint.
#[derive(Debug, Clone, Copy, Default)]
pub struct BorderedButtonStyle;

impl ButtonStyle for BorderedButtonStyle {
    /// The label semibold and in the tint, tertiary while disabled, padded, on a rounded raised
    /// surface that darkens while hovered and pressed, with an outline.
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let state = button.clone();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            let base = environment.color(ThemeColor::SurfaceRaised);
            let outline = environment.color(ThemeColor::Outline);

            ShapeStyle::Color(if !state.is_enabled() {
                // A disabled button is shown at rest, whatever the pointer does.
                base
            } else if state.is_pressed() {
                base.mix(
                    outline,
                    environment.token_opacity("classic.opacity.pressed.button.bordered"),
                )
            } else if state.is_hovered() {
                base.mix(
                    outline,
                    environment.token_opacity("classic.opacity.hover.button.bordered"),
                )
            } else {
                base
            })
        });
        let state = button.clone();
        let label_color = Prop::from_environment(move |environment: &EnvironmentValues| {
            if state.is_enabled() {
                environment.get::<TintKey>()
            } else {
                environment.color(ThemeColor::Tertiary)
            }
        });
        let outline_width = {
            let tokens = Environment::<TokensKey>::new().get();

            tokens.length(
                "classic.border.button",
                Environment::<ColorSchemeKey>::new().get(),
            )
        };

        button
            .label()
            .font(label_font())
            .foreground_style(label_color)
            .padding_insets(padding())
            .background_in(fill, Shape::rounded_rectangle(radius()))
            .overlay(
                Shape::rounded_rectangle(radius())
                    .stroke_border(ThemeColor::Outline, outline_width),
            )
    }
}

/// Just the label, in the colours around it, dimmed while pressed or disabled.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainButtonStyle;

impl ButtonStyle for PlainButtonStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let state = button.clone();

        button.label().opacity(Prop::from_environment(
            move |environment: &EnvironmentValues| {
                if !state.is_enabled() {
                    environment.token_opacity("classic.opacity.disabled.button.plain")
                } else if state.is_pressed() {
                    environment.token_opacity("classic.opacity.pressed.button.plain")
                } else {
                    1.0
                }
            },
        ))
    }
}
