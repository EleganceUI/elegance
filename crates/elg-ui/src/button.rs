//! The push button: a control that owns the press, hover and focus, and a style that draws it.

use crate::decoration::DecorationExt;
use crate::effects::EffectsExt;
use crate::environment::{Environment, EnvironmentKey, EnvironmentValues};
use crate::environment_ext::EnvironmentExt;
use crate::event_element::{DisabledKey, handler_ref};
use crate::events::{
    EventHandler, EventResult, HoverDelay, KeyEvent, KeyKind, PointerEvent, PointerKind, contains,
};
use crate::focus_ring::Ring;
use crate::font::{Font, FontExt, FontKey, Weight};
use crate::layout::Layout;
use crate::modifiers::ViewExt;
use crate::paint::DisplayList;
use crate::prop::Prop;
use crate::shapes::Shape;
use crate::target::{EventBinding, HandlerRef};
use crate::text::Text;
use crate::theme::{ColorSchemeKey, ThemeColor, TintKey};
use crate::tokens::TokensKey;
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{EdgeInsets, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, PointerButton};
use elg_reactive::{State, untrack};
use std::rc::Rc;

/// What a [`ButtonStyle`] draws a button from: its label, and its state. The state reads are
/// tracked, so use them in reactive arguments; the body of a style is made once.
#[derive(Clone)]
pub struct ButtonConfiguration {
    label: View,
    pressed: State<bool>,
    hovered: State<bool>,
    focused: State<bool>,
    enabled: Rc<dyn Fn() -> bool>,
}

impl ButtonConfiguration {
    /// What the button shows.
    pub fn label(&self) -> View {
        self.label.clone()
    }

    /// Pressed, with the pointer still over it.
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

/// How a button looks. The button handles the pointer, keys and focus itself; the style only draws.
pub trait ButtonStyle: 'static {
    /// The appearance of a button, made once for it, where the environment of the button is
    /// current.
    fn make_body(&self, button: ButtonConfiguration) -> View;
}

/// A style of buttons as the environment holds it.
#[derive(Clone)]
pub struct AnyButtonStyle(Rc<dyn ButtonStyle>);

impl AnyButtonStyle {
    pub fn new(style: impl ButtonStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the buttons below, which is read when a button is made.
pub struct ButtonStyleKey;

impl EnvironmentKey for ButtonStyleKey {
    type Value = AnyButtonStyle;

    const NAME: &'static str = "elg.button_style";

    fn default_value(_: &EnvironmentValues) -> AnyButtonStyle {
        AnyButtonStyle::new(ProminentButtonStyle)
    }
}

/// The style of the buttons inside a view.
pub trait ButtonExt: IntoView + Sized {
    fn button_style(self, style: impl ButtonStyle) -> View {
        self.environment::<ButtonStyleKey>(AnyButtonStyle::new(style))
    }
}

impl<V: IntoView> ButtonExt for V {}

/// What can stand for a button's label: a title, which is a text, or any view.
pub trait IntoLabel {
    fn into_label(self) -> View;
}

impl IntoLabel for &str {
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
    action: Rc<dyn Fn()>,
}

impl Button {
    pub fn new(label: impl IntoLabel, action: impl Fn() + 'static) -> Self {
        Self {
            label: label.into_label(),
            action: Rc::new(action),
        }
    }
}

impl IntoView for Button {
    fn into_view(self) -> View {
        View::new(ButtonNode {
            label: self.label,
            action: self.action,
        })
    }
}

struct ButtonNode {
    label: View,
    action: Rc<dyn Fn()>,
}

/// The behaviour of a button: the state its style looks at, and what presses and keys do. A
/// disabled button still takes a press, so that it blocks what is behind it.
struct ButtonHandler {
    action: Rc<dyn Fn()>,
    environment: EnvironmentValues,
    pressed: State<bool>,
    hovered: State<bool>,
    focused: State<bool>,
    /// The pointer went down on it and has not come up.
    down: bool,
    /// Space went down while it had focus: the action runs when it comes up.
    space_down: bool,
}

impl ButtonHandler {
    fn enabled(&self) -> bool {
        untrack(|| !self.environment.get::<DisabledKey>())
    }
}

impl EventHandler for ButtonHandler {
    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        if event.kind == PointerKind::Cancel {
            self.down = false;
            self.pressed.set(false);

            return EventResult::NONE;
        }

        if event.button != PointerButton::Left {
            return EventResult::NONE;
        }

        match event.kind {
            PointerKind::Down => {
                // A press of the pointer is the press, and not what a held Space began.
                self.space_down = false;

                if !self.enabled() {
                    return EventResult::consumed();
                }

                self.down = true;
                self.pressed.set(true);

                EventResult {
                    consumed: true,
                    cancellable: true,
                    ..EventResult::NONE
                }
            }
            PointerKind::Move => {
                // It looks pressed only while the pointer is over it, like native buttons.
                if self.down {
                    self.pressed.set(contains(frame, event.location));
                }

                EventResult::consumed()
            }
            PointerKind::Up => {
                let fire = self.down && contains(frame, event.location) && self.enabled();

                self.down = false;
                self.pressed.set(false);

                if fire {
                    (self.action)();
                }

                EventResult::consumed()
            }
            PointerKind::Cancel | PointerKind::Hover => EventResult::NONE,
        }
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        self.hovered.set(inside);

        EventResult::NONE
    }

    /// Like native buttons: Enter activates on press, and Space looks pressed while held and
    /// activates on release.
    fn key(&mut self, event: &KeyEvent) -> EventResult {
        if !matches!(event.key, Key::Space | Key::Enter) || !self.enabled() {
            return EventResult::NONE;
        }

        let down = event.kind == KeyKind::Down;

        if event.key == Key::Enter {
            if down && !event.repeat {
                (self.action)();
            }

            return EventResult::consumed();
        }

        if down {
            if !event.repeat {
                self.space_down = true;
                self.pressed.set(true);
            }
        } else if std::mem::take(&mut self.space_down) {
            self.pressed.set(false);
            (self.action)();
        }

        EventResult::consumed()
    }

    fn focusable(&self) -> bool {
        self.enabled()
    }

    fn focus(&mut self, focused: bool) -> EventResult {
        if !focused && std::mem::take(&mut self.space_down) {
            self.pressed.set(false);
        }

        self.focused.set(focused);

        EventResult::NONE
    }

    /// The highlight follows the pointer at once.
    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay::default())
    }
}

/// The element of a button: layout and painting are those of its body, and it is hit over all of
/// its frame, so what is inside never sees the press.
struct ButtonElement {
    binding: EventBinding,
    focus: Option<(crate::focus::FocusManager, Ring)>,
}

impl ButtonElement {
    fn body(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for ButtonElement {
    fn name(&self) -> &'static str {
        "Button"
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::body(layout, id).map_or(Size::default(), |body| {
            layout.size_that_fits(body, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(body) = Self::body(layout, id) {
            layout.place(body, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(body) = Self::body(layout, id) {
            layout.paint(body, list);
        }

        if let Some((focus, ring)) = &self.focus {
            ring.paint(focus, id, layout.frame_of(id), list);
        }
    }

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

impl ViewNode for ButtonNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let (pressed, hovered, focused) = (State::new(false), State::new(false), State::new(false));
        let enabled: Rc<dyn Fn() -> bool> = {
            let environment = environment.clone();

            Rc::new(move || !environment.get::<DisabledKey>())
        };
        let configuration = ButtonConfiguration {
            label: self.label.clone(),
            pressed: pressed.clone(),
            hovered: hovered.clone(),
            focused: focused.clone(),
            enabled,
        };

        // The style is chosen when the button is made, and it draws where the environment of the
        // button is current.
        let style = untrack(|| environment.get::<ButtonStyleKey>());
        let body = style.0.make_body(configuration);

        let handler: HandlerRef = handler_ref(ButtonHandler {
            action: self.action.clone(),
            environment: environment.clone(),
            pressed,
            hovered,
            focused,
            down: false,
            space_down: false,
        });
        let focus = untrack(|| Ring::focus_of(&environment));
        let id = context.tree().insert(ButtonElement {
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: false,
                environment: environment.clone(),
            },
            focus: focus.map(|focus| (focus, untrack(|| Ring::of(&environment)))),
        });

        context.bind(
            id,
            Prop::from_environment(|environment| !environment.get::<DisabledKey>()),
            |element: &mut ButtonElement, enabled| {
                element.binding.enabled = enabled;

                Change::None
            },
        );

        context.bind(
            id,
            Ring::prop(),
            |element: &mut ButtonElement, ring| match &mut element.focus {
                Some((_, current)) if *current != ring => {
                    *current = ring;

                    Change::Paint
                }
                _ => Change::None,
            },
        );

        let body = body.lower(&context.with_spacer_axis(None));

        context.tree().attach(id, body);

        id
    }
}

/// Src-over of `top` on `base`, in straight alpha.
fn over(base: Color, top: Color) -> Color {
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
