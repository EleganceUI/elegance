//! The picker: one of several options. A style draws it and chooses with it; the default shows every
//! option as a segment in a rounded track, the chosen one raised.

use crate::controls::button::{Button, ButtonConfiguration, ButtonStyle, IntoLabel};
use crate::controls::control::{IndexedSelection, IntoBinding, LiveIndexedSelection, length_here};
use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::events::event_element::DisabledKey;
use crate::ext::BasicView;
use crate::ext::{AnimationExt, LayoutExt, StyleExt, TextExt};
use crate::graphics::shapes::Shape;
use crate::layout::frame::Length;
use crate::layout::matched_geometry::Namespace;
use crate::stacks::HStack;
use crate::styles::theme::ThemeColor;
use crate::text::font::Font;
use crate::tree::ElementId;
use crate::view::branch::If;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{EdgeInsets, VerticalAlignment};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Binding, State, untrack};
use std::cell::RefCell;
use std::rc::Rc;

/// What a [`PickerStyle`] draws from: the labels of the options, which one is chosen, choosing
/// one, and whether the picker is enabled.
#[derive(Clone)]
pub struct PickerConfiguration {
    labels: Rc<[View]>,
    selection: IndexedSelection,
    enabled: Rc<dyn Fn() -> bool>,
}

impl PickerConfiguration {
    /// The labels of the options, in order: texts or any views.
    pub fn labels(&self) -> &[View] {
        &self.labels
    }

    /// The index of the chosen option, or none while the value matches no option. A tracked read.
    pub fn selected(&self) -> Option<usize> {
        self.selection.selected()
    }

    /// Chooses the option at `index`. An index past the last option chooses nothing.
    pub fn select(&self, index: usize) {
        self.selection.select(index);
    }

    /// False inside `.disabled(true)`. A tracked read.
    pub fn is_enabled(&self) -> bool {
        (self.enabled)()
    }
}

/// How a picker looks. The body is the whole picker: it handles choosing itself.
pub trait PickerStyle: 'static {
    /// The appearance of a picker, made once for it, where the environment of the picker is
    /// current.
    fn make_body(&self, picker: PickerConfiguration) -> View;
}

crate::environment::define_style_key! {
    any = AnyPickerStyle,
    key = PickerStyleKey,
    trait = PickerStyle,
    name = "elg.picker_style",
    default = SegmentedPickerStyle,
    any_doc = "A style of pickers as the environment holds it.",
    key_doc = "The style of the pickers below, which is read when a picker is made.",
}

/// One of several options. The value is that of the chosen option, and choosing one writes it; while
/// the value matches no option none is chosen, and when it matches several the first is.
pub struct Picker<T: 'static> {
    selection: Binding<T>,
    options: Vec<(T, View)>,
    style: Option<AnyPickerStyle>,
}

#[crate::dot_helpers]
impl<T: PartialEq + Clone + 'static> Picker<T> {
    /// A picker of `options`, each a value and its label: a title, or any view.
    pub fn new<L: IntoLabel>(
        selection: impl IntoBinding<T>,
        options: impl IntoIterator<Item = (T, L)>,
    ) -> Self {
        Self {
            selection: selection.into_binding(),
            options: options
                .into_iter()
                .map(|(value, label)| (value, label.into_label()))
                .collect(),
            style: None,
        }
    }

    /// Overrides the style of this picker.
    pub fn style(mut self, style: impl PickerStyle) -> Self {
        self.style = Some(AnyPickerStyle::new(style));

        self
    }
}

impl<T: PartialEq + Clone + 'static> IntoView for Picker<T> {
    fn into_view(self) -> View {
        let mut values = Vec::with_capacity(self.options.len());
        let mut labels = Vec::with_capacity(self.options.len());

        for (value, label) in self.options {
            values.push(value);
            labels.push(label);
        }

        let selection = IndexedSelection::new(self.selection, values);

        View::new(PickerNode {
            labels,
            selection,
            style: self.style,
        })
    }
}

impl<T: PartialEq + Clone + 'static> BasicView for Picker<T> {}

struct PickerShared {
    labels: Vec<ViewSlot>,
    selection: LiveIndexedSelection,
    environment: RefCell<EnvironmentValues>,
    version: State<u64>,
}

struct PickerNode {
    labels: Vec<View>,
    selection: IndexedSelection,
    style: Option<AnyPickerStyle>,
}

impl ViewNode for PickerNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<PickerStyleKey>()));
        let shared = Rc::new(PickerShared {
            labels: self.labels.iter().cloned().map(ViewSlot::new).collect(),
            selection: LiveIndexedSelection::new(self.selection.clone()),
            environment: RefCell::new(context.environment().clone()),
            version: State::new(0_u64),
        });
        let enabled: Rc<dyn Fn() -> bool> = {
            let shared = shared.clone();

            Rc::new(move || {
                shared.version.get();

                let environment = shared.environment.borrow().clone();

                !environment.get::<DisabledKey>()
            })
        };
        let config = PickerConfiguration {
            labels: shared.labels.iter().map(ViewSlot::view).collect(),
            selection: shared.selection.as_selection(),
            enabled,
        };

        // A picker has no element of its own: its body is lowered in its place.
        let id = style.0.make_body(config).lower(context);

        context.tree().keep_binding(id, "picker_selection", shared);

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
            .and_then(|old| old.downcast_ref::<PickerNode>())
        else {
            return false;
        };

        if self.labels.len() != old.labels.len() {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "picker_selection")
            .and_then(|entry| entry.downcast::<PickerShared>().ok())
        else {
            return false;
        };

        *shared.environment.borrow_mut() = context.environment().clone();
        shared.version.set(shared.version.peek() + 1);
        shared.selection.update(self.selection.clone());

        for (slot, label) in shared.labels.iter().zip(&self.labels) {
            slot.update(label);
        }

        true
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
            ShapeStyle::Color(if !selected() && state.is_pressed() {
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
            .frame_with(|o| o.width(Length::Fill))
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
        let places = Namespace::new();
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
                    label.clone().frame_with(|o| o.width(Length::Ideal)),
                    move || choose.select(index),
                )
                .style(segment)
                .into_view();

                crate::accessibility::with_accessibility(
                    button,
                    crate::accessibility::AccessibilitySpec {
                        selected: Some(is_selected),
                        ..crate::accessibility::AccessibilitySpec::default()
                    },
                )
                .matched_geometry(index, &places)
            })
            .collect();

        // One plate behind the segments, which goes from the one that was chosen to the one that is.
        let (chosen, is_chosen) = (picker.clone(), picker.clone());
        let plate = If::new(
            move || is_chosen.selected().is_some(),
            Shape::rounded_rectangle(length_here("classic.radius.picker.segment"))
                .fill(ThemeColor::SurfaceRaised)
                .matched_geometry_with(
                    move || chosen.selected().unwrap_or_default(),
                    &places,
                    |o| o.is_source(false),
                ),
        );

        let track = HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(length_here("classic.spacing.picker.segments"))
            .children(segments)
            .into_view()
            .background_view(plate)
            .padding(length_here("classic.padding.picker.track"))
            .background_in(
                ThemeColor::Outline,
                Shape::rounded_rectangle(length_here("classic.radius.picker.track")),
            )
            .frame_with(|o| o.height(Length::Ideal));

        crate::accessibility::with_accessibility(
            track,
            crate::accessibility::AccessibilitySpec {
                role: Some(crate::accessibility::AccessRole::Group),
                ..crate::accessibility::AccessibilitySpec::default()
            },
        )
    }
}

/// One radio option inside a [`RadioPickerStyle`]: an outer ring with an inner dot when selected,
/// beside the option's label.
struct RadioOptionStyle {
    selected: Rc<dyn Fn() -> bool>,
}

impl ButtonStyle for RadioOptionStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let (state, selected) = (button.clone(), self.selected.clone());
        let ring_color = Prop::from_environment(move |environment: &EnvironmentValues| {
            if !state.is_enabled() {
                environment.color(ThemeColor::Tertiary)
            } else if selected() {
                environment.get::<crate::styles::theme::TintKey>()
            } else if state.is_hovered() {
                environment.color(ThemeColor::Secondary)
            } else {
                environment.color(ThemeColor::Outline)
            }
        });

        let (state, selected) = (button.clone(), self.selected.clone());
        let dot_color = Prop::from_environment(move |environment: &EnvironmentValues| {
            let color = if !selected() {
                Color::CLEAR
            } else if !state.is_enabled() {
                environment.color(ThemeColor::Tertiary)
            } else {
                environment.get::<crate::styles::theme::TintKey>()
            };

            ShapeStyle::Color(color)
        });

        let state = button.clone();
        let text_color = Prop::from_environment(move |environment: &EnvironmentValues| {
            environment.color(if state.is_enabled() {
                ThemeColor::Primary
            } else {
                ThemeColor::Tertiary
            })
        });

        use crate::graphics::shapes::ShapeExt;

        let indicator = crate::stacks::ZStack::new()
            .child(
                crate::graphics::shapes::Circle
                    .stroke_border(ring_color, 1.5)
                    .frame(16.0, 16.0),
            )
            .child(
                crate::graphics::shapes::Circle
                    .fill(dot_color)
                    .frame(8.0, 8.0),
            )
            .into_view();

        HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(8.0)
            .child(indicator)
            .child(button.label().foreground_style(text_color))
            .into_view()
    }
}

/// Every option shown as a radio circle with its label, stacked vertically by default. Arrow keys
/// move the selection between options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadioPickerStyle {
    axis: elg_geometry::Axis,
    spacing: f32,
}

impl Default for RadioPickerStyle {
    fn default() -> Self {
        Self::new()
    }
}

#[crate::dot_helpers]
impl RadioPickerStyle {
    pub fn new() -> Self {
        Self {
            axis: elg_geometry::Axis::Vertical,
            spacing: 8.0,
        }
    }

    /// Arranges the radio options horizontally instead of vertically.
    pub fn horizontal() -> Self {
        Self {
            axis: elg_geometry::Axis::Horizontal,
            spacing: 14.0,
        }
    }

    /// Sets whether the radio options stack vertically or horizontally.
    pub fn axis(mut self, axis: impl Into<elg_geometry::Axis>) -> Self {
        self.axis = axis.into();

        self
    }

    /// Sets the spacing between radio options.
    pub fn spacing(mut self, spacing: impl crate::environment::prop::Number) -> Self {
        let spacing = spacing.to_f32();
        self.spacing = if spacing.is_finite() {
            spacing.max(0.0)
        } else {
            0.0
        };

        self
    }
}

impl PickerStyle for RadioPickerStyle {
    fn make_body(&self, picker: PickerConfiguration) -> View {
        use crate::events::KeyKind;
        use crate::ext::EventExt;
        use elg_platform::Key;

        let count = picker.labels().len();
        let items: Vec<View> = picker
            .labels()
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let (chosen, choose) = (picker.clone(), picker.clone());
                let is_selected: Rc<dyn Fn() -> bool> =
                    Rc::new(move || chosen.selected() == Some(index));
                let button = Button::new(label.clone(), move || choose.select(index))
                    .style(RadioOptionStyle {
                        selected: is_selected.clone(),
                    })
                    .into_view();

                crate::accessibility::with_accessibility(
                    button,
                    crate::accessibility::AccessibilitySpec {
                        role: Some(crate::accessibility::AccessRole::ListBoxOption),
                        selected: Some(is_selected),
                        ..crate::accessibility::AccessibilitySpec::default()
                    },
                )
            })
            .collect();

        let container = match self.axis {
            elg_geometry::Axis::Vertical => crate::stacks::VStack::new()
                .alignment(elg_geometry::HorizontalAlignment::Leading)
                .spacing(self.spacing)
                .children(items)
                .into_view(),
            elg_geometry::Axis::Horizontal => HStack::new()
                .alignment(VerticalAlignment::Center)
                .spacing(self.spacing)
                .children(items)
                .into_view(),
        };

        let nav = picker.clone();
        let axis = self.axis;
        let container = container.on_key(move |event| {
            if event.kind != KeyKind::Down || count == 0 {
                return false;
            }

            let step = match (axis, event.key) {
                (elg_geometry::Axis::Vertical, Key::Down)
                | (elg_geometry::Axis::Horizontal, Key::Right) => 1isize,
                (elg_geometry::Axis::Vertical, Key::Up)
                | (elg_geometry::Axis::Horizontal, Key::Left) => -1isize,
                _ => return false,
            };

            let current = untrack(|| nav.selected()).unwrap_or(0) as isize;
            let next = (current + step).rem_euclid(count as isize) as usize;
            nav.select(next);
            true
        });

        crate::accessibility::with_accessibility(
            container,
            crate::accessibility::AccessibilitySpec {
                role: Some(crate::accessibility::AccessRole::ListBox),
                ..crate::accessibility::AccessibilitySpec::default()
            },
        )
    }
}
