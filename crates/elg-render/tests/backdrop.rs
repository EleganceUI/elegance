//! Backdrop fills and blend modes: effects that read what the pass has drawn so far.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::{BackdropFill, BlendMode, Color, ShapeStyle};
use elg_render::display::{Command, Layer};

fn gray() -> Command {
    // sRGB 0.5 everywhere, which is 127.5 as a byte.
    rect(
        Rect::new(0.0, 0.0, 16.0, 16.0),
        CornerRadii::default(),
        Color::rgb(0.5, 0.5, 0.5),
    )
}

fn blended(mode: BlendMode, color: Color) -> Command {
    Command::Layer(Box::new(Layer {
        bounds: Rect::new(4.0, 4.0, 8.0, 8.0),
        opacity: 1.0,
        shadow: None,
        inner_shadow: None,
        blur: 0.0,
        blur_opaque: false,
        color_matrix: None,
        blend: mode,
        transform: None,
        mask: None,
        children: vec![rect(
            Rect::new(4.0, 4.0, 8.0, 8.0),
            CornerRadii::default(),
            color,
        )],
    }))
}

fn pixel(context: &elg_render::gpu::GpuContext, commands: Vec<Command>) -> [u8; 4] {
    draw(context, &scene(16, 16, Color::BLACK, commands)).at(8, 8)
}

#[test]
fn blend_modes_combine_the_layer_with_what_is_behind_it_in_srgb() {
    let Some(context) = context() else { return };
    let red = Color::rgb(1.0, 0.0, 0.0);
    // Backdrop (0.5, 0.5, 0.5), source (1, 0, 0), on straight sRGB values.
    let cases = [
        (BlendMode::Normal, [255, 0, 0]),
        (BlendMode::Multiply, [128, 0, 0]),
        (BlendMode::Screen, [255, 128, 128]),
        (BlendMode::Difference, [128, 128, 128]),
        (BlendMode::Darken, [128, 0, 0]),
        (BlendMode::Lighten, [255, 128, 128]),
        (BlendMode::PlusLighter, [255, 128, 128]),
    ];
    for (mode, [r, g, b]) in cases {
        let p = pixel(&context, vec![gray(), blended(mode, red)]);
        assert!(
            near(p[0], r, 2) && near(p[1], g, 2) && near(p[2], b, 2),
            "{mode:?}: {p:?}"
        );
    }
}

#[test]
fn a_blend_only_changes_what_the_layer_covers() {
    let Some(context) = context() else { return };
    let frame = draw(
        &context,
        &scene(
            16,
            16,
            Color::BLACK,
            vec![
                gray(),
                blended(BlendMode::Multiply, Color::rgb(1.0, 0.0, 0.0)),
            ],
        ),
    );
    assert!(
        near(frame.at(1, 1)[0], 128, 2),
        "outside the layer the backdrop stays: {:?}",
        frame.at(1, 1)
    );
    assert!(near(frame.at(1, 1)[1], 128, 2));
    assert_eq!(frame.at(8, 8)[1], 0);
}

#[test]
fn a_blended_layer_over_nothing_is_just_the_layer() {
    let Some(context) = context() else { return };
    // The window colour is the backdrop here, black, which multiplies everything to black.
    let p = pixel(
        &context,
        vec![blended(BlendMode::Multiply, Color::rgb(1.0, 0.0, 0.0))],
    );
    assert_eq!(p, [0, 0, 0, 255]);
    let p = pixel(
        &context,
        vec![blended(BlendMode::Screen, Color::rgb(1.0, 0.0, 0.0))],
    );
    assert_eq!(p, [255, 0, 0, 255]);
}

fn glass(blur: f32, saturation: f32, brightness: f32) -> Command {
    rect(
        Rect::new(0.0, 0.0, 16.0, 16.0),
        CornerRadii::default(),
        ShapeStyle::Backdrop(BackdropFill {
            blur,
            saturation,
            brightness,
            noise: 0.0,
            tint: Color::WHITE,
        }),
    )
}

#[test]
fn a_backdrop_without_blur_shows_what_is_behind_it() {
    let Some(context) = context() else { return };
    let p = pixel(&context, vec![gray(), glass(0.0, 1.0, 0.0)]);
    assert!(
        near(p[0], 128, 2) && near(p[1], 128, 2) && near(p[2], 128, 2),
        "{p:?}"
    );
}

#[test]
fn a_backdrop_can_be_made_brighter_and_grayer() {
    let Some(context) = context() else { return };
    let p = pixel(&context, vec![gray(), glass(0.0, 1.0, 0.2)]);
    // 0.5 + 0.2 in sRGB: 0.7 is 178.5 as a byte.
    assert!(near(p[0], 179, 3), "{p:?}");
    let red = rect(
        Rect::new(0.0, 0.0, 16.0, 16.0),
        CornerRadii::default(),
        Color::rgb(1.0, 0.0, 0.0),
    );
    let p = pixel(&context, vec![red, glass(0.0, 0.0, 0.0)]);
    assert!(
        p[0].abs_diff(p[1]) <= 2 && p[1].abs_diff(p[2]) <= 2 && p[0] > 30,
        "fully desaturated: {p:?}"
    );
}

#[test]
fn a_backdrop_inside_a_layer_reads_the_layer_not_the_window() {
    let Some(context) = context() else { return };
    let inside = Command::Layer(Box::new(Layer {
        bounds: Rect::new(0.0, 0.0, 16.0, 16.0),
        opacity: 1.0,
        shadow: None,
        inner_shadow: None,
        blur: 0.0,
        blur_opaque: false,
        color_matrix: None,
        blend: BlendMode::Normal,
        transform: None,
        mask: None,
        children: vec![glass(0.0, 1.0, 0.0)],
    }));
    // The window behind the layer is gray, but the layer holds only the glass: nothing to show.
    let p = pixel(&context, vec![gray(), inside]);
    assert!(
        near(p[0], 128, 2),
        "the glass reads an empty layer, which draws nothing over the gray: {p:?}"
    );
}

#[test]
fn passes_with_readers_still_draw_what_comes_after_them() {
    let Some(context) = context() else { return };
    let after = rect(
        Rect::new(10.0, 10.0, 4.0, 4.0),
        CornerRadii::default(),
        Color::WHITE,
    );
    let frame = draw(
        &context,
        &scene(
            16,
            16,
            Color::BLACK,
            vec![gray(), glass(2.0, 1.0, 0.0), after],
        ),
    );
    assert_eq!(frame.at(12, 12)[0], 255);
    assert!(near(frame.at(2, 2)[0], 128, 4), "{:?}", frame.at(2, 2));
}
