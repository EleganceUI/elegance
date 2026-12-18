//! A window's size in pixels is its own: at a scale that is not whole it can differ by a pixel from
//! its size in points times the scale rounded up, and everything drawn for it must fit that size.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Rect, Size};
use elg_paint::Color;
use elg_render::display::{Command, Scene};
use elg_render::gpu::{FrameOutcome, FrameRenderer};
use std::sync::Arc;

fn scene_with(bar: f32) -> Arc<Scene> {
    // 101 by 61 points at a scale of 1.5 is 151.5 by 91.5: 152 by 92 rounded up.
    let commands: Vec<Command> = vec![
        rect(
            Rect::new(0.0, 0.0, 101.0, 61.0),
            CornerRadii::default(),
            Color::new(0.2, 0.4, 0.8, 1.0),
        ),
        rect(
            Rect::new(bar, 10.0, 12.0, 40.0),
            CornerRadii::all(3.0),
            Color::new(0.9, 0.3, 0.2, 1.0),
        ),
    ];

    Arc::new(Scene {
        size: Size::new(101.0, 61.0),
        scale: 1.5,
        background: Color::BLACK,
        commands,
    })
}

fn whole(context: &elg_render::gpu::GpuContext, scene: &Arc<Scene>, pixels: (u32, u32)) -> Vec<u8> {
    let mut frames = FrameRenderer::new();

    frames.set_full_redraw(true);
    frames.render_sized(context, scene, pixels);

    frames.image().unwrap().read_pixels(context)
}

#[test]
fn a_window_a_pixel_smaller_or_larger_than_the_rounded_size_is_drawn_whole_and_in_part_alike() {
    let Some(context) = context() else { return };

    for pixels in [(151, 91), (152, 92), (153, 93), (152, 91)] {
        let mut frames = FrameRenderer::new();

        frames.render_sized(&context, &scene_with(20.0), pixels);

        let image = frames.image().unwrap();

        assert_eq!(
            (image.width, image.height),
            pixels,
            "the image has the window's size"
        );

        // The bar moves: only it is drawn again.
        let moved = scene_with(60.0);
        let outcome = frames.render_sized(&context, &moved, pixels);

        let FrameOutcome::Drawn(damage) = outcome else {
            panic!("a changed frame is drawn");
        };

        assert!(
            damage.area() < u64::from(pixels.0) * u64::from(pixels.1) / 2,
            "{pixels:?}"
        );

        for rect in &damage.rects {
            assert!(
                rect.x as u32 + rect.width <= pixels.0 && rect.y as u32 + rect.height <= pixels.1
            );
        }

        let partial = frames.image().unwrap().read_pixels(&context);
        let expected = whole(&context, &moved, pixels);

        let worst = partial
            .iter()
            .zip(&expected)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();

        assert!(worst <= 1, "{pixels:?}: {worst}");
        assert_eq!(
            context.errors().count(),
            0,
            "{:?}",
            context.errors().first()
        );
    }
}

#[test]
fn every_pixel_of_a_larger_window_is_drawn_not_only_those_the_rounded_size_covers() {
    let Some(context) = context() else { return };

    let pixels = (153, 93);
    let mut frames = FrameRenderer::new();

    frames.render_sized(&context, &scene_with(20.0), pixels);

    // The scene's own background colour covers its 152 by 92 pixels; the strip beyond is the
    // window's, cleared to the background and not left as it was.
    let image = Frame {
        pixels: frames.image().unwrap().read_pixels(&context),
        width: pixels.0 as usize,
    };

    assert_eq!(image.at(5, 5)[3], 255);
    assert_eq!(image.at(152, 92), [0, 0, 0, 255]);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}
