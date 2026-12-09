//! A blur of what is behind a view.

mod common;

use common::Window;
use elg_display::Command;
use elg_paint::{BackdropFill, Color, ShapeStyle};
use elg_reactive::State;
use elg_ui::{
    BackdropExt, BackdropOptions, Capsule, DecorationExt, IntoProp, IntoView, ShapeExt, ThemeBlur,
};

fn backdrops(window: &Window) -> Vec<BackdropFill> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => match &rect.fill {
                ShapeStyle::Backdrop(fill) => Some(*fill),
                _ => None,
            },
            Command::Path(path) => match &path.fill {
                ShapeStyle::Backdrop(fill) => Some(*fill),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn a_backdrop_blur_goes_behind_what_it_wraps_with_its_adjustments() {
    let window = Window::fill(
        elg_ui::Rectangle
            .fill(Color::WHITE)
            .into_view()
            .background(Color::new(0.0, 0.0, 0.0, 0.5))
            .backdrop_blur(
                20.0,
                BackdropOptions {
                    saturation: 1.8.into_prop(),
                    brightness: (-0.1).into_prop(),
                    noise: 0.02.into_prop(),
                },
            ),
    );
    let found = backdrops(&window);

    assert_eq!(found.len(), 1);
    assert_eq!(
        (
            found[0].blur,
            found[0].saturation,
            found[0].brightness,
            found[0].noise
        ),
        (20.0, 1.8, -0.1, 0.02)
    );

    // First the backdrop, then the tint, then the content.
    let first = &window.tree.paint(window.root, 1.0).commands[0];

    assert!(matches!(first, Command::Rect(rect) if matches!(rect.fill, ShapeStyle::Backdrop(_))));
}

#[test]
fn a_backdrop_blur_follows_its_state_and_takes_its_radius_from_the_theme() {
    let radius = State::new(10.0_f32);
    let saturation = State::new(1.0_f32);
    let mut window = Window::fill(
        elg_ui::Rectangle
            .fill(Color::CLEAR)
            .into_view()
            .backdrop_blur_in(
                radius.clone(),
                Capsule,
                BackdropOptions {
                    saturation: saturation.clone().into_prop(),
                    ..BackdropOptions::default()
                },
            ),
    );

    assert_eq!(backdrops(&window)[0].blur, 10.0);

    radius.set(30.0);
    saturation.set(0.0);
    window.frame();

    let now = backdrops(&window)[0];

    assert_eq!((now.blur, now.saturation), (30.0, 0.0));

    let themed = Window::fill(
        elg_ui::Rectangle
            .fill(Color::CLEAR)
            .into_view()
            .backdrop_blur(ThemeBlur::Xxl, BackdropOptions::default()),
    );

    assert_eq!(backdrops(&themed)[0].blur, 40.0);
}
