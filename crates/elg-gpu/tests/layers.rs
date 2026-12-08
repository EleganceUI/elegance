//! Layers: content drawn into its own image, then composited.

mod common;

use common::*;
use elg_display::{Clip, Command};
use elg_geometry::{CornerRadii, Rect};
use elg_paint::Color;

#[test]
fn a_layer_with_opacity_does_not_show_its_own_overlaps() {
    let Some(context) = context() else { return };
    let white = |x| {
        rect(
            Rect::new(x, 0.0, 8.0, 8.0),
            CornerRadii::default(),
            Color::WHITE,
        )
    };
    // Two overlapping white squares in a half-opaque group: the overlap is no brighter than the rest.
    let grouped = layer(
        Rect::new(0.0, 0.0, 16.0, 8.0),
        0.5,
        vec![white(0.0), white(4.0)],
    );
    let frame = draw(&context, &scene(16, 8, Color::BLACK, vec![grouped]));
    assert!(near(frame.at(2, 4)[0], 188, 2), "{:?}", frame.at(2, 4));
    assert!(
        near(frame.at(6, 4)[0], 188, 2),
        "the overlap: {:?}",
        frame.at(6, 4)
    );
    assert!(near(frame.at(10, 4)[0], 188, 2), "{:?}", frame.at(10, 4));
    assert_eq!(frame.at(14, 4)[0], 0);
    // Without the group, each half-opaque square blends separately and the overlap is brighter.
    let faded = |x| {
        rect(
            Rect::new(x, 0.0, 8.0, 8.0),
            CornerRadii::default(),
            Color::WHITE.with_alpha(0.5),
        )
    };
    let frame = draw(
        &context,
        &scene(16, 8, Color::BLACK, vec![faded(0.0), faded(4.0)]),
    );
    assert!(frame.at(6, 4)[0] > frame.at(2, 4)[0] + 20);
}

#[test]
fn nested_layers_multiply_their_opacities() {
    let Some(context) = context() else { return };
    let inner = layer(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        0.5,
        vec![rect(
            Rect::new(0.0, 0.0, 8.0, 8.0),
            CornerRadii::default(),
            Color::WHITE,
        )],
    );
    let outer = layer(Rect::new(0.0, 0.0, 8.0, 8.0), 0.5, vec![inner]);
    let frame = draw(&context, &scene(8, 8, Color::BLACK, vec![outer]));
    // A quarter of white in linear light is sRGB 137.
    assert!(near(frame.at(4, 4)[0], 137, 2), "{:?}", frame.at(4, 4));
}

#[test]
fn a_layer_is_limited_by_the_clips_around_it() {
    let Some(context) = context() else { return };
    let inside = layer(
        Rect::new(0.0, 0.0, 16.0, 16.0),
        1.0,
        vec![rect(
            Rect::new(0.0, 0.0, 16.0, 16.0),
            CornerRadii::default(),
            Color::WHITE,
        )],
    );
    let clipped = Command::Clip(Clip {
        rect: Rect::new(0.0, 0.0, 8.0, 16.0),
        radii: CornerRadii::default(),
        children: vec![inside],
    });
    let frame = draw(&context, &scene(16, 16, Color::BLACK, vec![clipped]));
    assert_eq!(frame.at(4, 8)[0], 255);
    assert_eq!(frame.at(12, 8)[0], 0);
}

#[test]
fn a_layer_far_taller_than_the_window_draws_its_visible_end() {
    let Some(context) = context() else { return };
    // 20000 points tall, moved so its last 50 rows show at the top of a 100 by 100 window.
    let content = vec![
        rect(
            Rect::new(0.0, -19950.0, 100.0, 20000.0),
            CornerRadii::default(),
            Color::BLACK,
        ),
        rect(
            Rect::new(0.0, 0.0, 100.0, 50.0),
            CornerRadii::default(),
            Color::rgb(1.0, 0.0, 0.0),
        ),
    ];
    let command = layer(Rect::new(0.0, -19950.0, 100.0, 20000.0), 1.0, content);
    let frame = draw(&context, &scene(100, 100, Color::WHITE, vec![command]));
    let red = frame.at(50, 25);
    assert!(red[0] >= 250 && red[1] <= 5 && red[2] <= 5, "{red:?}");
    assert_eq!(frame.at(50, 75), [255, 255, 255, 255]);
}

#[test]
fn a_layer_outside_the_window_or_fully_transparent_draws_nothing() {
    let Some(context) = context() else { return };
    let r = || {
        vec![rect(
            Rect::new(0.0, 0.0, 8.0, 8.0),
            CornerRadii::default(),
            Color::WHITE,
        )]
    };
    let away = layer(Rect::new(100.0, 100.0, 8.0, 8.0), 1.0, r());
    let invisible = layer(Rect::new(0.0, 0.0, 8.0, 8.0), 0.0, r());
    let not_a_number = layer(Rect::new(0.0, 0.0, 8.0, 8.0), f32::NAN, r());
    let frame = draw(
        &context,
        &scene(8, 8, Color::BLACK, vec![away, invisible, not_a_number]),
    );
    assert_eq!(frame.at(4, 4)[0], 0);
}

fn effect_layer(
    bounds: Rect,
    matrix: Option<elg_paint::ColorMatrix>,
    transform: Option<elg_paint::LayerTransform>,
    children: Vec<Command>,
) -> Command {
    Command::Layer(Box::new(elg_display::Layer {
        bounds,
        opacity: 1.0,
        shadow: None,
        inner_shadow: None,
        blur: 0.0,
        blur_opaque: false,
        color_matrix: matrix,
        blend: elg_paint::BlendMode::Normal,
        transform,
        mask: None,
        children,
    }))
}

#[test]
fn a_colour_filter_changes_the_layer_as_a_whole() {
    let Some(context) = context() else { return };
    let red = rect(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        CornerRadii::default(),
        Color::rgb(1.0, 0.0, 0.0),
    );
    let inverted = effect_layer(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        Some(elg_paint::ColorMatrix::invert(1.0)),
        None,
        vec![red.clone()],
    );
    let frame = draw(&context, &scene(8, 8, Color::BLACK, vec![inverted]));
    assert_eq!(frame.at(4, 4), [0, 255, 255, 255], "red inverts to cyan");
    let gray = effect_layer(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        Some(elg_paint::ColorMatrix::grayscale(1.0)),
        None,
        vec![red],
    );
    let frame = draw(&context, &scene(8, 8, Color::BLACK, vec![gray]));
    let p = frame.at(4, 4);
    assert!(
        p[0].abs_diff(p[1]) <= 2 && p[1].abs_diff(p[2]) <= 2 && p[0] > 40,
        "{p:?}"
    );
}

#[test]
fn a_layer_turns_and_scales_about_its_pivot() {
    let Some(context) = context() else { return };
    // A wide bar, turned a quarter turn about its centre, stands upright.
    let bar = rect(
        Rect::new(0.0, 12.0, 24.0, 4.0),
        CornerRadii::default(),
        Color::WHITE,
    );
    let turn = elg_paint::LayerTransform::rotate_scale(
        90.0,
        1.0,
        1.0,
        elg_geometry::Point::new(12.0, 14.0),
    );
    let turned = effect_layer(
        Rect::new(0.0, 0.0, 24.0, 28.0),
        None,
        Some(turn),
        vec![bar.clone()],
    );
    let frame = draw(&context, &scene(24, 28, Color::BLACK, vec![turned]));
    assert_eq!(frame.at(12, 3)[0], 255, "the bar's end is now at the top");
    assert_eq!(frame.at(12, 25)[0], 255, "and the other at the bottom");
    assert_eq!(frame.at(3, 14)[0], 0, "where it was, nothing is left");
    // Doubled about the corner, the bar reaches twice as far.
    let double =
        elg_paint::LayerTransform::rotate_scale(0.0, 2.0, 2.0, elg_geometry::Point::new(0.0, 0.0));
    let doubled = effect_layer(
        Rect::new(0.0, 0.0, 12.0, 8.0),
        None,
        Some(double),
        vec![rect(
            Rect::new(0.0, 0.0, 12.0, 4.0),
            CornerRadii::default(),
            Color::WHITE,
        )],
    );
    let frame = draw(&context, &scene(24, 16, Color::BLACK, vec![doubled]));
    assert_eq!(frame.at(20, 4)[0], 255);
    assert_eq!(frame.at(20, 10)[0], 0);
}
