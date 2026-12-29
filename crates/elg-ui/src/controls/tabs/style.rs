//! How tabs look: what a style is given of a tab and of its bar, and the styles that there are.

use super::TabPlacement;
use super::bar::{Bar, BarTab};
use crate::controls::button::{Button, PlainButtonStyle};
use crate::controls::control::{ControlState, enabled_cursor};
use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::ext::{AccessibilityExt, EventExt, LayoutExt, StyleExt, TextExt};
use crate::graphics::shapes::{Rectangle, Shape, ShapeExt};
use crate::layout::frame::Length;
use crate::stacks::HStack;
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::Text;
use crate::text::font::{Font, Weight};
use crate::view::foreach::ItemKey;
use crate::view::{IntoView, View};
use elg_geometry::{Alignment, CornerRadii, EdgeInsets};
use elg_paint::{Color, ShapeStyle};
use std::rc::Rc;

/// What a [`TabStyle`] draws one tab from: its label, and its state. The reads of the state are tracked, so use them
/// in reactive arguments; the body of a tab is made once.
#[derive(Clone)]
pub struct TabConfiguration {
    label: View,
    state: ControlState,
    bar: Rc<Bar>,
    tab: Rc<BarTab>,
}

impl TabConfiguration {
    pub(super) fn new(label: View, state: ControlState, bar: Rc<Bar>, tab: Rc<BarTab>) -> Self {
        Self {
            label,
            state,
            bar,
            tab,
        }
    }

    /// What the tab shows.
    pub fn label(&self) -> View {
        self.label.clone()
    }

    /// What tells the tab from every other, for `matched_geometry`; [`TabBarConfiguration::selected_id`] says that of
    /// the selected one.
    pub fn id(&self) -> ItemKey {
        key_of(self.tab.id)
    }

    /// Whether it is the selected one of its bar.
    pub fn is_selected(&self) -> bool {
        self.bar.chosen() == Some(self.tab.id)
    }

    /// Pressed, with the pointer still over it.
    pub fn is_pressed(&self) -> bool {
        self.state.pressed.get()
    }

    pub fn is_hovered(&self) -> bool {
        self.state.hovered.get()
    }

    /// Has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.state.focused.get()
    }

    /// False inside `.disabled(true)`.
    pub fn is_enabled(&self) -> bool {
        (self.state.enabled)()
    }

    /// The side of the content that the bar is on.
    pub fn placement(&self) -> TabPlacement {
        self.bar.placement
    }

    /// Whether the bar says how wide its tabs can be. The body is offered the width that the tab comes to then, and
    /// has to fill it; what it is drawn from has its own width otherwise.
    pub fn is_limited(&self) -> bool {
        self.bar.limits_tabs()
    }

    /// Selects the tab, as a press on it does.
    pub fn select(&self) {
        self.bar.select(&self.tab);
    }

    /// Whether the tab has an `on_close`.
    pub fn is_closable(&self) -> bool {
        self.tab.on_close.borrow().is_some()
    }

    /// Does what closes the tab, if it can be closed: what a button for it does.
    pub fn close(&self) {
        self.bar.close(&self.tab);
    }
}

/// What a [`TabStyle`] draws the bar from.
#[derive(Clone)]
pub struct TabBarConfiguration {
    tabs: View,
    bar: Rc<Bar>,
}

impl TabBarConfiguration {
    pub(super) fn new(tabs: View, bar: Rc<Bar>) -> Self {
        Self { tabs, bar }
    }

    /// The tabs and what is among them, which scroll where they are out of room.
    pub fn tabs(&self) -> View {
        self.tabs.clone()
    }

    /// The side of the content that the bar is on.
    pub fn placement(&self) -> TabPlacement {
        self.bar.placement
    }

    /// The [`id`](TabConfiguration::id) of the selected tab. A tracked read.
    pub fn selected_id(&self) -> Option<ItemKey> {
        self.bar.chosen().map(key_of)
    }
}

fn key_of(tab: u64) -> ItemKey {
    ItemKey::Number(tab as i64)
}

/// How the tabs of a [`TabBar`](super::TabBar) or a [`TabView`](super::TabView) look. The bar handles the pointer, keys,
/// focus and scrolling itself; the style only draws.
pub trait TabStyle: 'static {
    /// The appearance of one tab, made once for it, where the environment of the tab is current.
    fn make_body(&self, tab: TabConfiguration) -> View;

    /// What is around the tabs, which has to show [`TabBarConfiguration::tabs`]: a background, or a mark that moves
    /// from tab to tab. Just the tabs, unless a style says otherwise.
    fn make_bar(&self, bar: TabBarConfiguration) -> View {
        bar.tabs()
    }

    /// Whether a [`TabView`](super::TabView) has a line between its bar and the content.
    fn has_divider(&self) -> bool {
        false
    }
}

crate::environment::define_style_key! {
    any = AnyTabStyle,
    key = TabStyleKey,
    trait = TabStyle,
    name = "elg.tab_style",
    default = UnderlineTabStyle,
    any_doc = "A style of tabs as the environment holds it.",
    key_doc = "The style of the tabs below, which is read when a bar of tabs is made.",
}

/// The label in the font and colour of the built-in styles, as wide as it is, with `padding` around it; of tabs that
/// are one below the other it takes the width of the bar, and of those with limits the width that they come to.
fn padded_label(tab: &TabConfiguration, selected: ThemeColor, padding: EdgeInsets) -> View {
    let state = tab.clone();
    let foreground = Prop::from_environment(move |environment: &EnvironmentValues| {
        environment.color(if !state.is_enabled() {
            ThemeColor::Tertiary
        } else if state.is_selected() {
            selected
        } else if state.is_hovered() {
            ThemeColor::Primary
        } else {
            ThemeColor::Secondary
        })
    });
    let label = tab
        .label()
        .font(Font::platform(13.0, Weight::Medium))
        .foreground_style(foreground);
    let is_horizontal = tab.placement().is_horizontal();

    if tab.is_limited() {
        let alignment = if is_horizontal {
            Alignment::CENTER
        } else {
            Alignment::LEADING
        };

        return label
            .line_limit(1)
            .frame_with(|o| o.width(Length::Fill).alignment(alignment))
            .padding_insets(padding);
    }

    let label = label
        .frame_with(|o| o.width(Length::Ideal))
        .padding_insets(padding);

    if is_horizontal {
        return label;
    }

    label.frame_with(|o| o.width(Length::Fill).alignment(Alignment::LEADING))
}

/// The fill of a tab that is not selected: none, and a little of the outline's colour while it is hovered or pressed.
fn resting_fill(tab: &TabConfiguration, environment: &EnvironmentValues) -> Color {
    let outline = environment.color(ThemeColor::Outline);

    if !tab.is_enabled() {
        Color::CLEAR
    } else if tab.is_pressed() {
        outline.with_opacity(0.32)
    } else if tab.is_hovered() {
        outline.with_opacity(0.16)
    } else {
        Color::CLEAR
    }
}

/// The side of a tab that is towards the content.
fn content_edge(placement: TabPlacement) -> Alignment {
    match placement {
        TabPlacement::Top => Alignment::BOTTOM,
        TabPlacement::Bottom => Alignment::TOP,
        TabPlacement::Leading => Alignment::TRAILING,
        TabPlacement::Trailing => Alignment::LEADING,
    }
}

/// A line in the tint under the selected tab, on the side of the content: the default.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnderlineTabStyle;

impl TabStyle for UnderlineTabStyle {
    fn make_body(&self, tab: TabConfiguration) -> View {
        let state = tab.clone();
        let line = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if state.is_selected() {
                environment.get::<TintKey>()
            } else {
                Color::CLEAR
            })
        });
        let state = tab.clone();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(resting_fill(&state, environment))
        });
        let line = Rectangle.fill(line);
        let line = if tab.placement().is_horizontal() {
            line.frame(Length::Fill, 2.0)
        } else {
            line.frame(2.0, Length::Fill)
        };

        padded_label(&tab, ThemeColor::Primary, EdgeInsets::symmetric(12.0, 8.0))
            .overlay_aligned(line, content_edge(tab.placement()))
            .background_in(fill, Shape::rounded_rectangle(6.0))
            .pointer_style(enabled_cursor(tab.state.enabled.clone()))
    }

    fn has_divider(&self) -> bool {
        true
    }
}

/// The selected tab on a rounded fill in a light shade of the tint.
#[derive(Debug, Clone, Copy, Default)]
pub struct PillTabStyle;

impl TabStyle for PillTabStyle {
    fn make_body(&self, tab: TabConfiguration) -> View {
        let state = tab.clone();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if state.is_selected() {
                environment.get::<TintKey>().with_opacity(0.18)
            } else {
                resting_fill(&state, environment)
            })
        });

        padded_label(&tab, ThemeColor::Primary, EdgeInsets::symmetric(12.0, 6.0))
            .background_in(fill, Shape::capsule())
            .pointer_style(enabled_cursor(tab.state.enabled.clone()))
    }
}

/// Tabs like those of a browser: the selected one is a raised card that stands on the content, and a tab that can be
/// closed has a button for it.
#[derive(Debug, Clone, Copy, Default)]
pub struct CardTabStyle;

impl CardTabStyle {
    /// Round on the side away from the content.
    fn shape(placement: TabPlacement) -> Shape {
        let round = 8.0;

        Shape::rounded_rectangle_radii(match placement {
            TabPlacement::Top => CornerRadii::new(round, round, 0.0, 0.0),
            TabPlacement::Bottom => CornerRadii::new(0.0, 0.0, round, round),
            TabPlacement::Leading => CornerRadii::new(round, 0.0, 0.0, round),
            TabPlacement::Trailing => CornerRadii::new(0.0, round, round, 0.0),
        })
    }
}

impl TabStyle for CardTabStyle {
    fn make_body(&self, tab: TabConfiguration) -> View {
        let state = tab.clone();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if state.is_selected() {
                environment.color(ThemeColor::SurfaceRaised)
            } else {
                resting_fill(&state, environment)
            })
        });
        let state = tab.clone();
        let outline = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if state.is_selected() {
                environment.color(ThemeColor::Outline)
            } else {
                Color::CLEAR
            })
        });
        let shape = Self::shape(tab.placement());
        let label = padded_label(&tab, ThemeColor::Primary, EdgeInsets::symmetric(12.0, 8.0));
        let body = if tab.is_closable() {
            let closing = tab.clone();
            let close = Button::new(Text::new("×"), move || closing.close())
                .style(PlainButtonStyle)
                .foreground_style(ThemeColor::Secondary)
                .accessibility_label("Close");

            HStack::new()
                .spacing(0.0)
                .child(label)
                .child(close)
                .into_view()
                .padding_insets(EdgeInsets {
                    trailing: 10.0,
                    ..EdgeInsets::default()
                })
        } else {
            label
        };

        body.background_in(fill, shape.clone())
            .overlay(shape.stroke_border(outline, 1.0))
            .pointer_style(enabled_cursor(tab.state.enabled.clone()))
    }

    fn has_divider(&self) -> bool {
        true
    }
}
