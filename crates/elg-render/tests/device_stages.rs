//! A device is not lost by anything a frame asks of it: each kind of drawing, in turn on one device,
//! with the first thing that goes wrong named. It exists for the software adapter of Windows, which
//! lost its device somewhere around the blur pipeline and left every later test with a black image
//! and nothing to say which step it was.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Rect, Size};
use elg_paint::Color;
use elg_render::display::{Command, Layer, Scene};
use elg_render::gpu::{GpuContext, Renderer, Target};

fn scene(commands: Vec<Command>) -> Scene {
    Scene {
        size: Size::new(80.0, 60.0),
        scale: 1.0,
        background: Color::WHITE,
        commands,
    }
}

fn layer(blur: f32, opacity: f32, children: Vec<Command>) -> Command {
    Command::Layer(Box::new(Layer {
        bounds: Rect::new(10.0, 10.0, 40.0, 30.0),
        opacity,
        shadow: None,
        inner_shadow: None,
        blur,
        blur_opaque: false,
        color_matrix: None,
        blend: elg_paint::BlendMode::Normal,
        transform: None,
        mask: None,
        children,
    }))
}

fn square() -> Command {
    rect(
        Rect::new(10.0, 10.0, 40.0, 30.0),
        CornerRadii::default(),
        Color::rgb(1.0, 0.0, 0.0),
    )
}

/// Draws `scene`, waits for the GPU by reading the pixels, and says what went wrong, if anything.
fn stage(context: &GpuContext, name: &str, scene: &Scene) -> Result<(), String> {
    let mut renderer = Renderer::new();
    let target = Target::offscreen(context, scene.size.width as u32, scene.size.height as u32);

    renderer.render(context, scene, &target);

    // Before the wait for the GPU: what is wrong here is wrong in making or recording the frame.
    check(context, name, "making and recording")?;

    let pixels = target.read_pixels(context);

    check(context, name, "executing")?;

    if pixels.iter().all(|byte| *byte == 0) {
        return Err(format!("the stage \"{name}\" drew a black picture"));
    }

    Ok(())
}

/// An error when the device is lost or the context has counted an error, with the first.
fn check(context: &GpuContext, name: &str, phase: &str) -> Result<(), String> {
    if context.errors().device_lost() || context.errors().count() > 0 {
        return Err(format!(
            "at the stage \"{name}\", {phase}, the device is lost: {}, {} errors, the first: {:?}",
            context.errors().device_lost(),
            context.errors().count(),
            context.errors().first(),
        ));
    }

    Ok(())
}

/// A case of the gaussian tests, which fail on that adapter: a square of 100 points under a blur of
/// `blur` points, in a window with `margin` points around it (the tests make it 4 sigma and 8).
fn a_case_of_the_gaussian_tests(blur: f32, margin: f32) -> Scene {
    let side = 100.0;
    let square = rect(
        Rect::new(margin, margin, side, side),
        CornerRadii::default(),
        Color::BLACK,
    );

    Scene {
        size: Size::new(side + 2.0 * margin, side + 2.0 * margin),
        scale: 1.0,
        background: Color::WHITE,
        commands: vec![Command::Layer(Box::new(Layer {
            bounds: Rect::new(margin, margin, side, side),
            opacity: 1.0,
            shadow: None,
            inner_shadow: None,
            blur,
            blur_opaque: false,
            color_matrix: None,
            blend: elg_paint::BlendMode::Normal,
            transform: None,
            mask: None,
            children: vec![square],
        }))],
    }
}

#[test]
fn no_stage_of_drawing_loses_the_device() {
    let Some(context) = context() else { return };

    let stages = [
        ("a rectangle", scene(vec![square()])),
        (
            "a layer with an opacity",
            scene(vec![layer(0.0, 0.5, vec![square()])]),
        ),
        (
            "a blurred layer",
            scene(vec![layer(2.0, 1.0, vec![square()])]),
        ),
        (
            "a wider blur",
            scene(vec![layer(12.0, 1.0, vec![square()])]),
        ),
        (
            "the first case of the gaussian tests (no blur)",
            a_case_of_the_gaussian_tests(0.0, 8.0),
        ),
        (
            "the second case of the gaussian tests (half a point)",
            a_case_of_the_gaussian_tests(0.5, 9.0),
        ),
    ];

    for (name, scene) in &stages {
        if let Err(message) = stage(&context, name, scene) {
            panic!("{message}");
        }
    }
}

#[test]
fn a_stage_on_a_lost_device_says_so() {
    let Some(context) = context() else { return };

    context.lose_device();

    let message = stage(&context, "a rectangle", &scene(vec![square()])).unwrap_err();

    assert!(context.errors().device_lost());
    assert!(message.contains("the device is lost: true"), "{message}");
}
