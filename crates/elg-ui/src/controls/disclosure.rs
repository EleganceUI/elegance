//! The disclosure group: a collapsible section with a header and expandable body. A style draws
//! the header and reveals the body; collapsed content is not mounted until expanded.

use crate::accessibility::{AccessRole, AccessibilitySpec, ToggleState, with_accessibility};
use crate::controls::button::{Button, ButtonConfiguration, ButtonStyle, IntoLabel};
use crate::controls::control::{IntoBinding, enabled_cursor};
use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::events::event_element::DisabledKey;
use crate::events::handlers::EventExt;
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::shapes::{PathShapeOptions, Shape};
use crate::layout::modifiers::ViewExt;
use crate::stacks::{HStack, Spacer, VStack};
use crate::styles::theme::ThemeColor;
use crate::text::font::FontExt;
use crate::tree::ElementId;
use crate::view::branch::If;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::Animation;
use elg_geometry::{EdgeInsets, Edges, HorizontalAlignment, Path, Point, VerticalAlignment};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Binding, State, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct DisclosureShared {
    is_expanded: Cell<Binding<bool>>,
    environment: RefCell<EnvironmentValues>,
    version: State<u64>,
    label_slot: ViewSlot,
    content_slot: ViewSlot,
    animation: Option<Animation>,
}

impl DisclosureShared {
    fn expanded_now(&self) -> bool {
        self.version.get();
        self.is_expanded.get().get()
    }

    fn enabled_now(&self) -> bool {
        self.version.get();

        let environment = self.environment.borrow().clone();

        !environment.get::<DisabledKey>()
    }
}

/// What a [`DisclosureGroupStyle`] draws a disclosure group from: its header label, lazily mounted
/// content, expansion state, and toggle action. Reads are tracked; the style body is made once.
#[derive(Clone)]
pub struct DisclosureGroupConfiguration {
    shared: Rc<DisclosureShared>,
    content: View,
}

impl DisclosureGroupConfiguration {
    /// The header label shown next to the disclosure chevron.
    pub fn label(&self) -> View {
        self.shared.label_slot.view()
    }

    /// The expandable content view, mounted only while expanded.
    pub fn content(&self) -> View {
        self.content.clone()
    }

    /// Whether the group is currently expanded. A tracked read.
    pub fn is_expanded(&self) -> bool {
        self.shared.expanded_now()
    }

    /// Flips the expansion state inside the style's animation.
    pub fn toggle(&self) {
        let binding = self.shared.is_expanded.get();
        let next = !untrack(|| binding.get());

        match &self.shared.animation {
            Some(animation) => {
                elg_animation::with_animation(animation.clone(), || binding.set(next));
            }
            None => binding.set(next),
        }
    }

    /// False inside `.disabled(true)`. A tracked read.
    pub fn is_enabled(&self) -> bool {
        self.shared.enabled_now()
    }
}

/// How a disclosure group looks.
pub trait DisclosureGroupStyle: 'static {
    fn make_body(&self, group: DisclosureGroupConfiguration) -> View;

    /// The animation used when the user toggles the disclosure group.
    fn animation(&self) -> Option<Animation> {
        Some(Animation::smooth(0.2))
    }
}

crate::environment::define_style_key! {
    any = AnyDisclosureGroupStyle,
    key = DisclosureGroupStyleKey,
    trait = DisclosureGroupStyle,
    name = "elg.disclosure_group_style",
    default = DefaultDisclosureGroupStyle,
    any_doc = "A style of disclosure groups as the environment holds it.",
    key_doc = "The style of the disclosure groups below, which is read when one is made.",
}

/// A collapsible section with a header label and expandable content.
///
/// May be controlled by an external `Binding<bool>` (via [`DisclosureGroup::new`]) or manage its
/// own expansion state internally (via [`DisclosureGroup::uncontrolled`]).
pub struct DisclosureGroup {
    label: View,
    is_expanded: Option<Binding<bool>>,
    initially_expanded: bool,
    content: View,
    style: Option<AnyDisclosureGroupStyle>,
}

#[crate::dot_helpers]
impl DisclosureGroup {
    /// A controlled disclosure group whose expansion follows `is_expanded`.
    pub fn new(label: impl IntoLabel, is_expanded: impl IntoBinding<bool>) -> Self {
        Self {
            label: label.into_label(),
            is_expanded: Some(is_expanded.into_binding()),
            initially_expanded: false,
            content: View::empty(),
            style: None,
        }
    }

    /// An uncontrolled disclosure group that owns its own expansion state, collapsed by default.
    pub fn uncontrolled(label: impl IntoLabel) -> Self {
        Self {
            label: label.into_label(),
            is_expanded: None,
            initially_expanded: false,
            content: View::empty(),
            style: None,
        }
    }

    /// Sets whether an uncontrolled disclosure group starts expanded.
    pub fn initially_expanded(mut self, expanded: bool) -> Self {
        self.initially_expanded = expanded;

        self
    }

    /// Sets the content revealed when the group is expanded.
    pub fn content(mut self, content: impl IntoView) -> Self {
        self.content = content.into_view();

        self
    }

    /// Overrides the style of this disclosure group.
    pub fn style(mut self, style: impl DisclosureGroupStyle) -> Self {
        self.style = Some(AnyDisclosureGroupStyle::new(style));

        self
    }
}

impl IntoView for DisclosureGroup {
    fn into_view(self) -> View {
        let node = View::new(DisclosureGroupNode {
            label: self.label,
            is_expanded: self.is_expanded,
            initially_expanded: self.initially_expanded,
            content: self.content,
            style: self.style,
        });

        with_accessibility(
            node,
            AccessibilitySpec {
                role: Some(AccessRole::Group),
                ..AccessibilitySpec::default()
            },
        )
    }
}

struct DisclosureGroupNode {
    label: View,
    is_expanded: Option<Binding<bool>>,
    initially_expanded: bool,
    content: View,
    style: Option<AnyDisclosureGroupStyle>,
}

impl ViewNode for DisclosureGroupNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<DisclosureGroupStyleKey>()));
        let environment = context.environment().clone();
        let is_expanded = self
            .is_expanded
            .unwrap_or_else(|| State::new(self.initially_expanded).binding());

        let shared = Rc::new(DisclosureShared {
            is_expanded: Cell::new(is_expanded),
            environment: RefCell::new(environment),
            version: State::new(0),
            label_slot: ViewSlot::new(self.label.clone()),
            content_slot: ViewSlot::new(self.content.clone()),
            animation: style.0.animation(),
        });

        let expanded_shared = shared.clone();
        let content = If::new(
            Prop::from_fn(move || expanded_shared.expanded_now()),
            shared.content_slot.view(),
        )
        .into_view();

        let config = DisclosureGroupConfiguration {
            shared: shared.clone(),
            content,
        };

        let id = style.0.make_body(config).lower(context);

        context.tree().keep_binding(id, "disclosure_shared", shared);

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
            .and_then(|old| old.downcast_ref::<DisclosureGroupNode>())
        else {
            return false;
        };

        if self.is_expanded.is_some() != old.is_expanded.is_some() {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "disclosure_shared")
            .and_then(|entry| entry.downcast::<DisclosureShared>().ok())
        else {
            return false;
        };

        if let Some(binding) = self.is_expanded {
            shared.is_expanded.set(binding);
        }

        *shared.environment.borrow_mut() = context.environment().clone();
        shared.label_slot.update(&self.label);
        shared.content_slot.update(&self.content);
        shared.version.set(shared.version.peek() + 1);

        true
    }
}

struct DisclosureHeaderStyle;

impl ButtonStyle for DisclosureHeaderStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let state = button.clone();
        let bg = Prop::from_environment(move |environment: &EnvironmentValues| {
            let color = if !state.is_enabled() {
                Color::CLEAR
            } else if state.is_pressed() {
                environment.color(ThemeColor::Outline).with_opacity(0.32)
            } else if state.is_hovered() {
                environment.color(ThemeColor::Outline).with_opacity(0.18)
            } else {
                Color::CLEAR
            };
            ShapeStyle::Color(color)
        });

        let state = button.clone();
        let cursor = enabled_cursor(Rc::new(move || state.is_enabled()));

        button
            .label()
            .padding_insets(EdgeInsets::symmetric(6.0, 5.0))
            .background_in(bg, Shape::rounded_rectangle(6.0))
            .pointer_style(cursor)
    }
}

fn chevron_path() -> Path {
    let mut path = Path::new();
    path.move_to(Point::new(3.5, 2.0));
    path.line_to(Point::new(7.5, 5.5));
    path.line_to(Point::new(3.5, 9.0));
    path
}

/// The default disclosure group look: a clickable header row with a rotating chevron beside the
/// label, and indented content below when expanded.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultDisclosureGroupStyle;

impl DisclosureGroupStyle for DefaultDisclosureGroupStyle {
    fn make_body(&self, group: DisclosureGroupConfiguration) -> View {
        let state = group.clone();
        let angle = Prop::from_fn(move || if state.is_expanded() { 90.0 } else { 0.0 });

        let state = group.clone();
        let chevron_color = Prop::from_environment(move |environment: &EnvironmentValues| {
            environment.color(if state.is_enabled() {
                ThemeColor::Secondary
            } else {
                ThemeColor::Tertiary
            })
        });

        let state = group.clone();
        let label_color = Prop::from_environment(move |environment: &EnvironmentValues| {
            environment.color(if state.is_enabled() {
                ThemeColor::Primary
            } else {
                ThemeColor::Tertiary
            })
        });

        let chevron = Shape::path(chevron_path(), PathShapeOptions::default())
            .stroke(chevron_color, 1.6)
            .frame(11.0, 11.0)
            .rotation_effect(angle);

        let header_row = HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(6.0)
            .child(chevron)
            .child(group.label().foreground_style(label_color))
            .child(Spacer::new())
            .into_view();

        let toggle_group = group.clone();
        let toggle_state = group.clone();
        let header = Button::new(header_row, move || toggle_group.toggle())
            .style(DisclosureHeaderStyle)
            .into_view();
        let header = with_accessibility(
            header,
            AccessibilitySpec {
                toggled: Some(Rc::new(move || {
                    Some(if toggle_state.is_expanded() {
                        ToggleState::On
                    } else {
                        ToggleState::Off
                    })
                })),
                ..AccessibilitySpec::default()
            },
        );

        let body = group
            .content()
            .padding_edges(Edges::LEADING, 18.0)
            .padding_edges(Edges::TOP, 4.0);

        VStack::new()
            .alignment(HorizontalAlignment::Leading)
            .spacing(0.0)
            .child(header)
            .child(body)
            .into_view()
    }
}
