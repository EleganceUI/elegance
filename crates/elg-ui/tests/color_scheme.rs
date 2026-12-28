//! The color scheme a view is drawn in, which a view can set for what is inside it.

mod common;

use common::Window;
use elg_geometry::Rect;
use elg_paint::ShapeStyle;
use elg_reactive::{State, flush_effects};
use elg_render::display::Command;
use elg_ui::{
    ColorScheme, EnvironmentExt, IntoView, LayoutExt, Rectangle, ShapeExt, Theme, ThemeColor,
    ThemeKey,
};

fn background(window: &Window) -> ShapeStyle {
    let commands = window.tree.paint(window.root, 1.0).commands;

    match &commands[0] {
        Command::Rect(rect) => {
            assert_eq!(rect.rect, Rect::new(0.0, 0.0, 10.0, 10.0));

            rect.fill.clone()
        }
        other => panic!("{other:?}"),
    }
}

fn in_scheme(scheme: impl elg_ui::IntoProp<ColorScheme>) -> Window {
    Window::fill(
        Rectangle
            .fill(ThemeColor::Background)
            .into_view()
            .frame(10.0, 10.0)
            .color_scheme(scheme)
            .environment::<ThemeKey>(Theme::classic()),
    )
}

#[test]
fn a_view_is_drawn_in_the_scheme_it_is_given_and_it_follows_a_state() {
    let theme = Theme::classic();
    let colour = |scheme| ShapeStyle::Color(theme.colors(scheme).background);

    assert_ne!(colour(ColorScheme::Light), colour(ColorScheme::Dark));
    assert_eq!(
        background(&in_scheme(ColorScheme::Dark)),
        colour(ColorScheme::Dark)
    );
    assert_eq!(
        background(&in_scheme(ColorScheme::Light)),
        colour(ColorScheme::Light)
    );

    let scheme = State::new(ColorScheme::Light);
    let window = in_scheme(scheme);

    assert_eq!(background(&window), colour(ColorScheme::Light));

    scheme.set(ColorScheme::Dark);
    flush_effects();

    assert_eq!(background(&window), colour(ColorScheme::Dark));
}
