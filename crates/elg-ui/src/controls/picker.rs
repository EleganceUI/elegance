//! The picker: one of several options. A style draws it and chooses with it; the default shows every
//! option as a segment in a rounded track, the chosen one raised.

use crate::controls::button::{Button, ButtonConfiguration, ButtonExt, ButtonStyle};
use crate::controls::control::{IntoBinding, length_here};
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::Prop;
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::shapes::Shape;
use crate::layout::modifiers::{FlexibleFrameOptions, ViewExt};
use crate::stacks::HStack;
use crate::styles::theme::ThemeColor;
use crate::text::Text;
use crate::text::font::{Font, FontExt};
use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{EdgeInsets, VerticalAlignment};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Binding, untrack};
use std::rc::Rc;

/// What a [`PickerStyle`] draws from: the labels of the options, which one is chosen, and choosing
/// one.
#[derive(Clone)]
pub struct PickerConfiguration {
    labels: Vec<String>,
    selected: Rc<dyn Fn() -> Option<usize>>,
    select: Rc<dyn Fn(usize)>,
}

impl PickerConfiguration {
    /// The labels of the options, in order.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// The index of the chosen option, or none while the value matches no option. A tracked read.
    pub fn selected(&self) -> Option<usize> {
        (self.selected)()
    }

    /// Chooses the option at `index`. An index past the last option chooses nothing.
    pub fn select(&self, index: usize) {
        if index < self.labels.len() {
            (self.select)(index);
        }
    }
}

/// How a picker looks. The body is the whole picker: it handles choosing itself.
pub trait PickerStyle: 'static {
    /// The appearance of a picker, made once for it, where the environment of the picker is
    /// current.
    fn make_body(&self, picker: PickerConfiguration) -> View;
}

/// A style of pickers as the environment holds it.
#[derive(Clone)]
pub struct AnyPickerStyle(Rc<dyn PickerStyle>);

impl AnyPickerStyle {
    pub fn new(style: impl PickerStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the pickers below, which is read when a picker is made.
pub struct PickerStyleKey;

impl EnvironmentKey for PickerStyleKey {
    type Value = AnyPickerStyle;

    const NAME: &'static str = "elg.picker_style";

    fn default_value(_: &EnvironmentValues) -> AnyPickerStyle {
        AnyPickerStyle::new(SegmentedPickerStyle)
    }
}

/// The style of the pickers inside a view.
#[crate::dot_helpers]
pub trait PickerExt: IntoView + Sized {
    fn picker_style(self, style: impl PickerStyle) -> View {
        self.environment::<PickerStyleKey>(AnyPickerStyle::new(style))
    }
}

impl<V: IntoView> PickerExt for V {}

/// One of several options. The value is that of the chosen option, and choosing one writes it; while
/// the value matches no option none is chosen, and when it matches several the first is.
pub struct Picker<T: 'static> {
    selection: Binding<T>,
    options: Vec<(T, String)>,
}

impl<T: PartialEq + Clone + 'static> Picker<T> {
    pub fn new<S: Into<String>>(
        selection: impl IntoBinding<T>,
        options: impl IntoIterator<Item = (T, S)>,
    ) -> Self {
        Self {
            selection: selection.into_binding(),
            options: options
                .into_iter()
                .map(|(value, label)| (value, label.into()))
                .collect(),
        }
    }
}

impl<T: PartialEq + Clone + 'static> IntoView for Picker<T> {
    fn into_view(self) -> View {
        let labels = self
            .options
            .iter()
            .map(|(_, label)| label.clone())
            .collect();
        let options = Rc::new(self.options);

        let selected: Rc<dyn Fn() -> Option<usize>> = {
            let (selection, options) = (self.selection, options.clone());

            Rc::new(move || {
                let current = selection.get();

                options.iter().position(|(value, _)| *value == current)
            })
        };
        let select: Rc<dyn Fn(usize)> = {
            let selection = self.selection;

            Rc::new(move |index| {
                if let Some((value, _)) = options.get(index) {
                    selection.set(value.clone());
                }
            })
        };

        View::new(PickerNode {
            configuration: PickerConfiguration {
                labels,
                selected,
                select,
            },
        })
    }
}

struct PickerNode {
    configuration: PickerConfiguration,
}

// TODO(update): update in place (`ViewNode::update`): swap the binding and the options, and keep the menu open where it
// is. Until then it is made again where its view changes.
impl ViewNode for PickerNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = untrack(|| context.environment().get::<PickerStyleKey>());

        // A picker has no element of its own: its body is lowered in its place.
        style.0.make_body(self.configuration.clone()).lower(context)
    }
}

/// A segment: the chosen one is raised.
struct SegmentStyle {
    selected: Rc<dyn Fn() -> bool>,
}

impl ButtonStyle for SegmentStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let font = Prop::from_environment(|environment: &EnvironmentValues| {
            Font::platform(
                environment.token_font_size("classic.font.picker.segment.size"),
                crate::text::font::Weight::new(
                    environment.token_font_weight("classic.font.picker.segment.weight"),
                ),
            )
        });

        let (state, selected) = (button.clone(), self.selected.clone());
        let color = Prop::from_environment(move |environment: &EnvironmentValues| {
            environment.color(if !state.is_enabled() {
                ThemeColor::Tertiary
            } else if selected() || state.is_hovered() {
                ThemeColor::Primary
            } else {
                ThemeColor::Secondary
            })
        });

        let (state, selected) = (button.clone(), self.selected.clone());
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if selected() {
                environment.color(ThemeColor::SurfaceRaised)
            } else if state.is_pressed() {
                environment.color(ThemeColor::Outline).with_opacity(
                    environment.token_opacity("classic.opacity.pressed.picker.segment"),
                )
            } else {
                Color::CLEAR
            })
        });

        let padding = EdgeInsets::symmetric(
            length_here("classic.padding.picker.segment.x"),
            length_here("classic.padding.picker.segment.y"),
        );

        button
            .label()
            .font(font)
            .foreground_style(color)
            .padding_insets(padding)
            .frame_flexible(FlexibleFrameOptions {
                max_width: Some(f32::INFINITY),
                ..FlexibleFrameOptions::default()
            })
            .background_in(
                fill,
                Shape::rounded_rectangle(length_here("classic.radius.picker.segment")),
            )
    }
}

/// Every option visible, as a segment in a rounded track in the outline colour; the chosen one is
/// raised. The segments share the width, a label keeps its width, and each takes focus on its own:
/// Tab moves between them and Space or Enter chooses. The sizes are the tokens `classic.*.picker.*`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SegmentedPickerStyle;

impl PickerStyle for SegmentedPickerStyle {
    fn make_body(&self, picker: PickerConfiguration) -> View {
        let segments: Vec<View> = picker
            .labels()
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let (chosen, choose) = (picker.clone(), picker.clone());
                let is_selected: Rc<dyn Fn() -> bool> =
                    Rc::new(move || chosen.selected() == Some(index));
                let segment = SegmentStyle {
                    selected: is_selected.clone(),
                };

                // The label keeps its width: the stack offers equal shares, and a longer label
                // would wrap though all of them fit.
                let button = Button::new(
                    Text::new(label.clone())
                        .into_view()
                        .fixed_size_axes(true, false),
                    move || choose.select(index),
                )
                .into_view()
                .button_style(segment);

                crate::accessibility::with_accessibility(
                    button,
                    crate::accessibility::AccessibilitySpec {
                        selected: Some(is_selected),
                        ..crate::accessibility::AccessibilitySpec::default()
                    },
                )
            })
            .collect();

        let track = HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(length_here("classic.spacing.picker.segments"))
            .children(segments)
            .into_view()
            .padding(length_here("classic.padding.picker.track"))
            .background_in(
                ThemeColor::Outline,
                Shape::rounded_rectangle(length_here("classic.radius.picker.track")),
            )
            .fixed_size_axes(false, true);

        crate::accessibility::with_accessibility(
            track,
            crate::accessibility::AccessibilitySpec {
                role: Some(crate::accessibility::AccessRole::Group),
                ..crate::accessibility::AccessibilitySpec::default()
            },
        )
    }
}
