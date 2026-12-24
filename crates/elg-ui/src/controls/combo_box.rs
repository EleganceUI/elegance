//! The combo box: an editable text field paired with a filterable dropdown list. Typing filters
//! options while keeping keyboard focus in the field; Up/Down/Enter/Escape drive the dropdown.

use crate::accessibility::{AccessRole, AccessibilitySpec, with_accessibility};
use crate::controls::button::{Button, ButtonConfiguration, ButtonExt, ButtonStyle};
use crate::controls::control::IntoBinding;
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::{IntoProp, Prop};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::event_element::DisabledKey;
use crate::events::handlers::EventExt;
use crate::events::{KeyKind, PointerStyle};
use crate::floating::popover::PopoverExt;
use crate::floating::{FloatingAlignment, FloatingBoundary, FloatingEdge, FloatingOverflow};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::shapes::{PathShapeOptions, Shape};
use crate::layout::modifiers::{FlexibleFrameOptions, ViewExt};
use crate::layout::size_observer::SizeObserverExt;
use crate::scroll::ScrollView;
use crate::stacks::{HStack, VStack};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::Text;
use crate::text::font::{Font, FontExt, Weight};
use crate::text::text_field::{PlainTextFieldStyle, TextField, TextFieldExt};
use crate::tree::ElementId;
use crate::view::foreach::ForEach;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Alignment, EdgeInsets, HorizontalAlignment, Path, Point, VerticalAlignment};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::{Binding, State, effect, untrack};
use std::rc::Rc;

/// What a [`ComboBoxStyle`] draws a combo box from: the editable field, dropdown state, and toggle
/// action.
#[derive(Clone)]
pub struct ComboBoxConfiguration {
    field: View,
    open: State<bool>,
    enabled: Rc<dyn Fn() -> bool>,
}

impl ComboBoxConfiguration {
    /// The editable text field inside the combo box.
    pub fn field(&self) -> View {
        self.field.clone()
    }

    /// Whether the options dropdown is currently shown. A tracked read.
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Toggles the dropdown open or closed.
    pub fn toggle(&self) {
        if untrack(|| (self.enabled)()) {
            let next = !untrack(|| self.open.get());
            self.open.set(next);
        }
    }

    /// False inside `.disabled(true)`. A tracked read.
    pub fn is_enabled(&self) -> bool {
        (self.enabled)()
    }
}

/// How a combo box's input container looks.
pub trait ComboBoxStyle: 'static {
    fn make_body(&self, combo: ComboBoxConfiguration) -> View;
}

/// A style of combo boxes as the environment holds it.
#[derive(Clone)]
pub struct AnyComboBoxStyle(Rc<dyn ComboBoxStyle>);

impl AnyComboBoxStyle {
    pub fn new(style: impl ComboBoxStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the combo boxes below, which is read when a combo box is made.
pub struct ComboBoxStyleKey;

impl EnvironmentKey for ComboBoxStyleKey {
    type Value = AnyComboBoxStyle;

    const NAME: &'static str = "elg.combo_box_style";

    fn default_value(_: &EnvironmentValues) -> AnyComboBoxStyle {
        AnyComboBoxStyle::new(DefaultComboBoxStyle)
    }
}

/// The style of the combo boxes inside a view.
#[crate::dot_helpers]
pub trait ComboBoxExt: IntoView + Sized {
    fn combo_box_style(self, style: impl ComboBoxStyle) -> View {
        self.environment::<ComboBoxStyleKey>(AnyComboBoxStyle::new(style))
    }
}

impl<V: IntoView> ComboBoxExt for V {}

/// An editable text field paired with a filterable popup list of options.
pub struct ComboBox {
    placeholder: Prop<String>,
    value: Binding<String>,
    options: Vec<String>,
    allow_custom: bool,
    case_sensitive: bool,
    max_visible: usize,
}

#[crate::dot_helpers]
impl ComboBox {
    pub fn new<S: Into<String>>(
        placeholder: impl IntoProp<String>,
        value: impl IntoBinding<String>,
        options: impl IntoIterator<Item = S>,
    ) -> Self {
        Self {
            placeholder: placeholder.into_prop(),
            value: value.into_binding(),
            options: options.into_iter().map(Into::into).collect(),
            allow_custom: true,
            case_sensitive: false,
            max_visible: 8,
        }
    }

    /// Whether arbitrary text not in `options` is kept on submit (default `true`).
    pub fn allow_custom(mut self, allow: bool) -> Self {
        self.allow_custom = allow;

        self
    }

    /// Whether substring filtering is case-sensitive (default `false`).
    pub fn case_sensitive(mut self, sensitive: bool) -> Self {
        self.case_sensitive = sensitive;

        self
    }

    /// Maximum number of option rows visible before the dropdown scrolls (default `8`).
    pub fn max_visible(mut self, count: usize) -> Self {
        self.max_visible = count.max(1);

        self
    }
}

impl IntoView for ComboBox {
    fn into_view(self) -> View {
        let value = self.value;
        let node = View::new(ComboBoxNode {
            placeholder: self.placeholder,
            value,
            options: Rc::new(self.options),
            allow_custom: self.allow_custom,
            case_sensitive: self.case_sensitive,
            max_visible: self.max_visible,
        });

        with_accessibility(
            node,
            AccessibilitySpec {
                role: Some(AccessRole::TextField),
                value: Some(Prop::from_fn(move || value.get())),
                ..AccessibilitySpec::default()
            },
        )
    }
}

fn filter_options(options: &[String], query: &str, case_sensitive: bool) -> Vec<String> {
    if query.is_empty() {
        return options.to_vec();
    }
    if case_sensitive {
        options
            .iter()
            .filter(|opt| opt.contains(query))
            .cloned()
            .collect()
    } else {
        let needle = query.to_lowercase();
        options
            .iter()
            .filter(|opt| opt.to_lowercase().contains(&needle))
            .cloned()
            .collect()
    }
}

struct ComboBoxNode {
    placeholder: Prop<String>,
    value: Binding<String>,
    options: Rc<Vec<String>>,
    allow_custom: bool,
    case_sensitive: bool,
    max_visible: usize,
}

// TODO(update): update in place (`ViewNode::update`) by swapping options and rebinding the value.
impl ViewNode for ComboBoxNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let style = untrack(|| environment.get::<ComboBoxStyleKey>());
        let value = self.value;
        let options = self.options.clone();
        let case_sensitive = self.case_sensitive;
        let allow_custom = self.allow_custom;
        let max_visible = self.max_visible;

        let open = State::new(false);
        let highlighted = State::new(0usize);
        let field_width = State::new(200.0f32);
        let last_valid = State::new(untrack(|| value.get()));
        let suppress_open = State::new(false);
        let initialized = State::new(false);

        // Open the popup automatically when the user edits the text (unless just chosen from list).
        {
            let opts = options.clone();
            effect(move || {
                let current = value.get();
                if !untrack(|| initialized.get()) {
                    initialized.set(true);
                    return;
                }
                if untrack(|| suppress_open.get()) {
                    suppress_open.set(false);
                    return;
                }
                let matches = filter_options(&opts, &current, case_sensitive);
                highlighted.set(0);
                if !matches.is_empty() {
                    open.set(true);
                } else {
                    open.set(false);
                }
            });
        }

        let choose = {
            Rc::new(move |picked: String| {
                suppress_open.set(true);
                last_valid.set(picked.clone());
                value.set(picked);
                open.set(false);
            })
        };

        let opts_key = options.clone();
        let choose_key = choose.clone();
        let opts_submit = options.clone();
        let choose_submit = choose.clone();

        let field = TextField::new(self.placeholder.clone(), value)
            .on_key(move |event| {
                if event.kind != KeyKind::Down {
                    return false;
                }
                let query = untrack(|| value.get());
                let matches = filter_options(&opts_key, &query, case_sensitive);

                match event.key {
                    Key::Down => {
                        if !untrack(|| open.get()) {
                            highlighted.set(0);
                            open.set(!matches.is_empty());
                        } else if !matches.is_empty() {
                            let next = (untrack(|| highlighted.get()) + 1) % matches.len();
                            highlighted.set(next);
                        }
                        true
                    }
                    Key::Up => {
                        if untrack(|| open.get()) && !matches.is_empty() {
                            let cur = untrack(|| highlighted.get());
                            let next = if cur == 0 { matches.len() - 1 } else { cur - 1 };
                            highlighted.set(next);
                            true
                        } else {
                            false
                        }
                    }
                    Key::Enter => {
                        if untrack(|| open.get()) && !matches.is_empty() {
                            let idx = untrack(|| highlighted.get()).min(matches.len() - 1);
                            choose_key(matches[idx].clone());
                            true
                        } else {
                            false
                        }
                    }
                    Key::Escape if untrack(|| open.get()) => {
                        open.set(false);
                        true
                    }
                    _ => false,
                }
            })
            .on_submit(move || {
                let current = untrack(|| value.get());
                let matches = filter_options(&opts_submit, &current, case_sensitive);
                if untrack(|| open.get()) && !matches.is_empty() {
                    let idx = untrack(|| highlighted.get()).min(matches.len() - 1);
                    choose_submit(matches[idx].clone());
                } else if !allow_custom {
                    let exact = opts_submit.iter().find(|opt| {
                        if case_sensitive {
                            *opt == &current
                        } else {
                            opt.eq_ignore_ascii_case(&current)
                        }
                    });
                    if let Some(found) = exact {
                        last_valid.set(found.clone());
                    } else if let Some(first) = matches.first() {
                        choose_submit(first.clone());
                    } else {
                        suppress_open.set(true);
                        value.set(untrack(|| last_valid.get()));
                    }
                }
            })
            .into_view()
            .text_field_style(PlainTextFieldStyle);

        let enabled: Rc<dyn Fn() -> bool> = Rc::new(move || !environment.get::<DisabledKey>());
        let config = ComboBoxConfiguration {
            field,
            open,
            enabled,
        };

        let opts_popup = options.clone();
        let choose_popup = choose.clone();
        let max_height = (max_visible as f32 * 30.0).min(260.0);

        let body = style
            .0
            .make_body(config)
            .on_size_change(move |size| {
                if size.width > 1 {
                    field_width.set(size.width as f32);
                }
            })
            .popover_with(
                open,
                move || {
                    let opts = opts_popup.clone();
                    let choose = choose_popup.clone();
                    let items = Prop::from_fn(move || {
                        let q = value.get();
                        filter_options(&opts, &q, case_sensitive)
                            .into_iter()
                            .enumerate()
                            .collect::<Vec<_>>()
                    });
                    let list = ForEach::new(
                        items,
                        |(idx, label)| format!("{idx}:{label}"),
                        move |(idx, label)| {
                            let label_click = label.clone();
                            let choose = choose.clone();
                            let idx = *idx;
                            let is_hi = Rc::new(move || highlighted.get() == idx);

                            Button::new(Text::new(label.clone()), move || {
                                choose(label_click.clone())
                            })
                            .into_view()
                            .button_style(ComboOptionStyle { highlighted: is_hi })
                        },
                    );

                    let w = untrack(|| field_width.get()).max(140.0);
                    ScrollView::new(
                        VStack::new()
                            .alignment(HorizontalAlignment::Leading)
                            .spacing(2.0)
                            .child(list)
                            .into_view()
                            .padding(4.0),
                    )
                    .into_view()
                    .frame_flexible(FlexibleFrameOptions {
                        min_width: Some(w),
                        max_width: Some(w.max(280.0)),
                        max_height: Some(max_height),
                        ..FlexibleFrameOptions::default()
                    })
                },
                |options| {
                    options
                        .edge(FloatingEdge::Bottom)
                        .alignment(FloatingAlignment::Start)
                        // Fewer letters bring more options, which must not cover the field.
                        .overflow(FloatingOverflow::Flip)
                        .spacing(4.0)
                        .boundary(FloatingBoundary::Window)
                        .padded(false)
                },
            );

        body.lower(context)
    }
}

struct ComboOptionStyle {
    highlighted: Rc<dyn Fn() -> bool>,
}

impl ButtonStyle for ComboOptionStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let (state, hi) = (button.clone(), self.highlighted.clone());
        let bg = Prop::from_environment(move |environment: &EnvironmentValues| {
            let color = if state.is_pressed() {
                environment.get::<TintKey>().with_opacity(0.32)
            } else if hi() || state.is_hovered() {
                environment.get::<TintKey>().with_opacity(0.20)
            } else {
                Color::CLEAR
            };
            ShapeStyle::Color(color)
        });

        button
            .label()
            .font(Font::platform(13.0, Weight::Regular))
            .foreground_style(ThemeColor::Primary)
            .padding_insets(EdgeInsets::symmetric(8.0, 5.0))
            .frame_flexible(FlexibleFrameOptions {
                max_width: Some(f32::INFINITY),
                alignment: Alignment::LEADING,
                ..FlexibleFrameOptions::default()
            })
            .background_in(bg, Shape::rounded_rectangle(5.0))
            .pointer_style(PointerStyle::Pointer)
    }
}

struct ChevronButtonStyle;

impl ButtonStyle for ChevronButtonStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let state = button.clone();
        let bg = Prop::from_environment(move |environment: &EnvironmentValues| {
            let color = if !state.is_enabled() {
                Color::CLEAR
            } else if state.is_pressed() {
                environment.color(ThemeColor::Outline).with_opacity(0.40)
            } else if state.is_hovered() {
                environment.color(ThemeColor::Outline).with_opacity(0.20)
            } else {
                Color::CLEAR
            };
            ShapeStyle::Color(color)
        });

        button
            .label()
            .frame(24.0, 24.0)
            .background_in(bg, Shape::rounded_rectangle(5.0))
            .pointer_style(PointerStyle::Pointer)
    }
}

fn down_chevron_path() -> Path {
    let mut path = Path::new();
    path.move_to(Point::new(2.0, 3.5));
    path.line_to(Point::new(5.5, 7.5));
    path.line_to(Point::new(9.0, 3.5));
    path
}

/// The default combo box look: a rounded surface container with the editable field and a trailing
/// dropdown chevron button.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultComboBoxStyle;

impl ComboBoxStyle for DefaultComboBoxStyle {
    fn make_body(&self, combo: ComboBoxConfiguration) -> View {
        let state = combo.clone();
        let chevron_color = Prop::from_environment(move |environment: &EnvironmentValues| {
            environment.color(if state.is_enabled() {
                ThemeColor::Secondary
            } else {
                ThemeColor::Tertiary
            })
        });

        let chevron = Shape::path(down_chevron_path(), PathShapeOptions::default())
            .stroke(chevron_color, 1.5)
            .frame(11.0, 11.0);

        let toggle_combo = combo.clone();
        let toggle = Button::new(chevron, move || toggle_combo.toggle())
            .into_view()
            .button_style(ChevronButtonStyle);

        let shape = Shape::rounded_rectangle(7.0);
        HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(4.0)
            .child(combo.field())
            .child(toggle)
            .into_view()
            .padding_insets(EdgeInsets {
                top: 2.0,
                bottom: 2.0,
                leading: 8.0,
                trailing: 3.0,
            })
            .background_in(ThemeColor::Surface, shape.clone())
            .overlay(shape.stroke_border(ThemeColor::Outline, 1.0))
    }
}
