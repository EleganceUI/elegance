//! The buttons of a custom title bar: minimize, maximize or restore, and close.

use crate::accessibility::AccessibilityExt;
use crate::controls::button::{Button, ButtonConfiguration, ButtonExt, ButtonStyle};
use crate::environment::prop::Prop;
use crate::environment::{Environment, EnvironmentValues};
use crate::events::handlers::EventExt;
use crate::graphics::decoration::DecorationExt;
use crate::graphics::icon::{Icon, icon};
use crate::graphics::shapes::Circle;
use crate::layout::modifiers::ViewExt;
use crate::stacks::HStack;
use crate::styles::theme::ThemeColor;
use crate::text::font::{FontExt, Weight};
use crate::view::branch::If;
use crate::view::{IntoView, View};
use crate::window::window_host::{WindowKey, WindowRef};
use elg_paint::{Color, ShapeStyle};
use elg_platform::TitleBar;

/// How the window controls look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowControlsStyle {
    /// The system's: caption buttons on Windows and Linux, traffic lights on macOS.
    #[default]
    Automatic,
    /// Minimize, maximize and close buttons, as on Windows.
    Caption,
    /// Three coloured circles, as on macOS.
    TrafficLights,
}

/// Which window controls show, and how they look. The close button always shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowControls {
    style: WindowControlsStyle,
    minimize: bool,
    maximize: bool,
}

impl Default for WindowControls {
    fn default() -> Self {
        Self {
            style: WindowControlsStyle::Automatic,
            minimize: true,
            maximize: true,
        }
    }
}

#[crate::dot_helpers]
impl WindowControls {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn style(mut self, style: impl Into<WindowControlsStyle>) -> Self {
        let style = style.into();

        self.style = style;

        self
    }

    /// Whether the minimize button shows.
    pub fn minimize(mut self, show: bool) -> Self {
        self.minimize = show;

        self
    }

    /// Whether the maximize and restore button shows. It is not hidden for a window that cannot
    /// be resized: say so.
    pub fn maximize(mut self, show: bool) -> Self {
        self.maximize = show;

        self
    }
}

/// The width and height of a caption button, in points.
const CAPTION_SIZE: (f32, f32) = (46.0, 32.0);
/// The diameter of a traffic light, in points.
const LIGHT_SIZE: f32 = 12.0;

impl IntoView for WindowControls {
    fn into_view(self) -> View {
        // Made where it is used, so that it acts on the window it is in.
        View::component(move || {
            let window = Environment::<WindowKey>::new().get();
            let mut style = self.style;

            if style == WindowControlsStyle::Automatic {
                // Never in the place of the system's own controls: only a window that has none gets
                // these.
                if window.title_bar() != TitleBar::Hidden {
                    return View::empty();
                }

                style = if elg_core::Os::current() == elg_core::Os::MacOs {
                    WindowControlsStyle::TrafficLights
                } else {
                    WindowControlsStyle::Caption
                };
            }

            let controls = match style {
                WindowControlsStyle::TrafficLights => traffic_lights(self, &window),
                _ => caption_controls(self, &window),
            };

            // Like the buttons of the system, they never take the keyboard focus.
            controls.focusable(false)
        })
    }
}

fn caption_icon(which: Icon) -> View {
    icon(which, 10.0, Weight::Regular)
}

fn caption_controls(options: WindowControls, window: &WindowRef) -> View {
    let mut row = HStack::new().spacing(0.0);

    if options.minimize {
        let target = window.clone();

        row = row.child(
            Button::new(caption_icon(Icon::Minimize), move || target.minimize())
                .button_style(CaptionStyle::new(false, window))
                .accessibility_label("Minimize"),
        );
    }

    if options.maximize {
        let target = window.clone();
        let reading = window.clone();
        let naming = window.clone();
        let label = If::new(
            Prop::from_fn(move || reading.is_maximized()),
            caption_icon(Icon::Restore),
        )
        .otherwise(caption_icon(Icon::Maximize));
        // Named for what it does now, as its icon shows.
        let name = Prop::from_fn(move || {
            if naming.is_maximized() {
                "Restore"
            } else {
                "Maximize"
            }
            .to_owned()
        });

        row = row.child(
            Button::new(label, move || target.toggle_maximized())
                .button_style(CaptionStyle::new(false, window))
                .accessibility_label(name),
        );
    }

    let target = window.clone();

    row = row.child(
        Button::new(caption_icon(Icon::Close), move || target.close())
            .button_style(CaptionStyle::new(true, window))
            .accessibility_label("Close"),
    );

    row.into_view()
}

fn traffic_lights(options: WindowControls, window: &WindowRef) -> View {
    let mut row = HStack::new().spacing(8.0);
    let target = window.clone();

    row = row.child(
        Button::new(View::empty(), move || target.close())
            .button_style(LightStyle::new(Color::hex(0xFF5F57), window))
            .accessibility_label("Close"),
    );

    if options.minimize {
        let target = window.clone();

        row = row.child(
            Button::new(View::empty(), move || target.minimize())
                .button_style(LightStyle::new(Color::hex(0xFEBC2E), window))
                .accessibility_label("Minimize"),
        );
    }

    if options.maximize {
        let target = window.clone();

        row = row.child(
            Button::new(View::empty(), move || target.toggle_maximized())
                .button_style(LightStyle::new(Color::hex(0x28C840), window))
                .accessibility_label("Maximize"),
        );
    }

    row.into_view()
        .padding_edges(elg_geometry::Edges::HORIZONTAL, 12.0)
}

/// A caption button: the close one turns red while the pointer is on it, the others turn grey.
struct CaptionStyle {
    close: bool,
    window: WindowRef,
}

impl CaptionStyle {
    fn new(close: bool, window: &WindowRef) -> Self {
        Self {
            close,
            window: window.clone(),
        }
    }
}

impl ButtonStyle for CaptionStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let (close, window) = (self.close, self.window.clone());
        let state = button.clone();
        let foreground = Prop::from_environment(move |environment: &EnvironmentValues| {
            if close && (state.is_hovered() || state.is_pressed()) {
                Color::WHITE
            } else if window.is_active() {
                environment.color(ThemeColor::Primary)
            } else {
                environment.color(ThemeColor::Tertiary)
            }
        });
        let state = button.clone();
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            let primary = environment.color(ThemeColor::Primary);

            ShapeStyle::Color(if close {
                let red = Color::hex(0xC42B1C);

                if state.is_pressed() {
                    red.with_opacity(0.8)
                } else if state.is_hovered() {
                    red
                } else {
                    Color::CLEAR
                }
            } else if state.is_pressed() {
                primary.with_opacity(0.14)
            } else if state.is_hovered() {
                primary.with_opacity(0.08)
            } else {
                Color::CLEAR
            })
        });

        button
            .label()
            .foreground_style(foreground)
            .frame(CAPTION_SIZE.0, CAPTION_SIZE.1)
            .background(fill)
    }
}

/// A traffic light: a circle of the colour it was given, grey while the window is not active.
struct LightStyle {
    color: Color,
    window: WindowRef,
}

impl LightStyle {
    fn new(color: Color, window: &WindowRef) -> Self {
        Self {
            color,
            window: window.clone(),
        }
    }
}

impl ButtonStyle for LightStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let (color, window) = (self.color, self.window.clone());
        let fill = Prop::from_environment(move |environment: &EnvironmentValues| {
            let base = if window.is_active() {
                color
            } else {
                environment.color(ThemeColor::Outline)
            };

            ShapeStyle::Color(if button.is_pressed() {
                base.mix(Color::BLACK, 0.2)
            } else {
                base
            })
        });

        View::empty()
            .frame(LIGHT_SIZE, LIGHT_SIZE)
            .background_in(fill, Circle)
    }
}
