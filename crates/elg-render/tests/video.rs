//! Video frames drawn into a window: where they go, how they look, and that a new frame of a source
//! is drawn whatever else the frame changes.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Point, Rect, Size};
use elg_paint::{Color, linear_to_srgb, srgb_to_linear};
use elg_render::display::{
    Command, ContentMode, FrameSource, PixelFormat, Scene, Scroll, VideoCommand, VideoFrame,
    VideoFrames, YuvMatrix, next_source_id,
};
use elg_render::gpu::{Effects, FrameRenderer, build_plan_framed};
use std::sync::{Arc, Mutex};

/// A source whose frame the test sets.
#[derive(Debug)]
struct Feed {
    id: u64,
    frame: Mutex<Option<VideoFrame>>,
}

impl Feed {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            id: next_source_id(),
            frame: Mutex::new(None),
        })
    }

    /// Shows an NV12 picture of `width` by `height` whose luma is `lumas` in order, repeated, over
    /// neutral chroma, limited range.
    fn show_grey(&self, (width, height): (u32, u32), frame_id: u64, lumas: &[u8]) {
        let (w, h) = (width as usize, height as usize);

        let mut pixels: Vec<u8> = (0..w * h).map(|i| lumas[i % lumas.len()]).collect();

        pixels.extend(vec![128; w.div_ceil(2) * h.div_ceil(2) * 2]);

        *self.frame.lock().unwrap() = Some(VideoFrame {
            source: self.id,
            frame_id,
            width,
            height,
            format: PixelFormat::Nv12,
            matrix: YuvMatrix::Bt601,
            full_range: false,
            pixels: pixels.into(),
            external: None,
        });
    }

    fn clear(&self) {
        *self.frame.lock().unwrap() = None;
    }
}

impl FrameSource for Feed {
    fn id(&self) -> u64 {
        self.id
    }

    fn version(&self) -> u64 {
        self.frame
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |f| f.frame_id)
    }

    fn frame(&self) -> Option<VideoFrame> {
        self.frame.lock().unwrap().clone()
    }
}

fn video(
    feed: &Arc<Feed>,
    rect: Rect,
    uv: Rect,
    opacity: f32,
    content_mode: Option<ContentMode>,
) -> Command {
    Command::Video(VideoCommand {
        rect,
        uv,
        source: feed.clone(),
        frame_version: feed.version(),
        opacity,
        content_mode,
    })
}

const WHOLE: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 1.0,
    height: 1.0,
};

fn planned(scene: &Scene) -> elg_render::gpu::Plan {
    let videos = VideoFrames::of(scene);

    build_plan_framed(
        scene,
        Effects::Full,
        &Default::default(),
        None,
        None,
        Some(&videos),
        None,
    )
}

fn big_scene(commands: Vec<Command>) -> Scene {
    Scene {
        size: Size::new(300.0, 200.0),
        scale: 2.0,
        background: Color::BLACK,
        commands,
    }
}

fn instances(plan: &elg_render::gpu::Plan) -> &[elg_render::gpu::QuadInstance] {
    &plan.passes.last().unwrap().batch.instances
}

#[test]
fn a_picture_fits_its_rectangle_centred_and_a_backwards_uv_mirrors_it() {
    let feed = Feed::new();

    feed.show_grey((100, 200), 1, &[100]);

    let mirrored = Rect::new(1.0, 1.0, -1.0, -1.0);
    let rect = Rect::new(10.0, 20.0, 200.0, 100.0);
    let scene = big_scene(vec![video(
        &feed,
        rect,
        mirrored,
        0.5,
        Some(ContentMode::Fit),
    )]);
    let plan = planned(&scene);
    let quad = instances(&plan)[0];

    // Scale 2: the picture is 50 by 100 points, in the middle of the rectangle.
    assert_eq!(quad.rect, [170.0, 40.0, 100.0, 200.0]);
    assert_eq!(quad.shape, [1.0, 1.0, 0.0, 0.0]);
    assert_eq!(quad.color[3], 0.5);

    // A new picture of another shape is placed by its own size.
    feed.show_grey((400, 100), 2, &[100]);

    let plan = planned(&scene);

    assert_eq!(instances(&plan)[0].rect, [20.0, 90.0, 400.0, 100.0]);
}

#[test]
fn a_picture_that_fills_reaches_past_its_rectangle_and_shows_only_inside_it() {
    let feed = Feed::new();

    feed.show_grey((100, 200), 1, &[100]);

    let rect = Rect::new(10.0, 20.0, 200.0, 100.0);
    let scene = big_scene(vec![video(
        &feed,
        rect,
        WHOLE,
        1.0,
        Some(ContentMode::Fill),
    )]);
    let quad = instances(&planned(&scene))[0];

    // 200 by 400 points, centred on the rectangle, and the rectangle is all that shows of it.
    assert_eq!(quad.rect, [20.0, -260.0, 400.0, 800.0]);
    assert_eq!(quad.clip_scissor, [20.0, 40.0, 400.0, 200.0]);
}

#[test]
fn without_a_content_mode_the_rectangle_is_used_as_it_is() {
    let feed = Feed::new();

    feed.show_grey((100, 200), 1, &[100]);

    let rect = Rect::new(10.0, 20.0, 200.0, 100.0);
    let scene = big_scene(vec![video(&feed, rect, WHOLE, 1.0, None)]);

    assert_eq!(
        instances(&planned(&scene))[0].rect,
        [20.0, 40.0, 400.0, 200.0]
    );
}

#[test]
fn a_source_with_no_drawable_frame_draws_nothing_and_is_not_unsupported() {
    let feed = Feed::new();
    let rect = Rect::new(10.0, 20.0, 200.0, 100.0);
    let scene = big_scene(vec![
        video(&feed, rect, WHOLE, 1.0, Some(ContentMode::Fit)),
        video(&feed, rect, WHOLE, 0.0, None),
    ]);

    // No frame at all.
    let plan = planned(&scene);

    assert!(instances(&plan).is_empty());
    assert_eq!(plan.passes.last().unwrap().batch.unsupported, 0);

    // A frame with no height.
    feed.show_grey((100, 0), 1, &[100]);

    assert!(instances(&planned(&scene)).is_empty());

    // A frame, but a command that is not seen.
    feed.show_grey((4, 4), 1, &[100]);

    assert_eq!(instances(&planned(&scene)).len(), 1);

    // Planning without the frames cannot draw video, and says so.
    let blind = build_plan_framed(
        &scene,
        Effects::Full,
        &Default::default(),
        None,
        None,
        None,
        None,
    );

    assert_eq!(blind.passes.last().unwrap().batch.unsupported, 2);
}

fn frame_scene(commands: Vec<Command>) -> Scene {
    scene(4, 2, Color::BLACK, commands)
}

/// The sRGB byte a limited-range grey luma shows as.
fn grey(luma: u8) -> u8 {
    ((f32::from(luma) - 16.0) / 219.0 * 255.0).round() as u8
}

#[test]
fn a_frame_is_drawn_as_the_colour_it_converts_to_and_a_backwards_uv_mirrors_it() {
    let Some(context) = context() else { return };
    let feed = Feed::new();
    let lumas = [16, 80, 150, 235];

    feed.show_grey((4, 2), 1, &lumas);

    let whole = Rect::new(0.0, 0.0, 4.0, 2.0);
    let straight = frame_scene(vec![video(&feed, whole, WHOLE, 1.0, None)]);
    let flipped = frame_scene(vec![video(
        &feed,
        whole,
        Rect::new(1.0, 0.0, -1.0, 1.0),
        1.0,
        None,
    )]);

    let shown = draw(&context, &straight);
    let mirrored = draw(&context, &flipped);

    for (x, luma) in lumas.iter().enumerate() {
        for y in 0..2 {
            assert!(near(shown.at(x, y)[0], grey(*luma), 1), "({x}, {y})");
            assert!(near(mirrored.at(3 - x, y)[0], grey(*luma), 1), "({x}, {y})");
            assert_eq!(shown.at(x, y)[3], 255);
        }
    }

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_frame_drawn_with_opacity_blends_in_linear_light() {
    let Some(context) = context() else { return };
    let feed = Feed::new();

    feed.show_grey((4, 2), 1, &[235]);

    let whole = Rect::new(0.0, 0.0, 4.0, 2.0);
    let half = frame_scene(vec![video(&feed, whole, WHOLE, 0.5, None)]);
    let shown = draw(&context, &half);

    // White at half over black, in linear light.
    let expected = (linear_to_srgb(0.5 * srgb_to_linear(1.0)) * 255.0).round() as u8;

    assert!(near(shown.at(1, 1)[0], expected, 2), "{:?}", shown.at(1, 1));
}

fn window(commands: Vec<Command>) -> Scene {
    scene(40, 20, Color::BLACK, commands)
}

fn largest_gap(a: &[u8], b: &[u8]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

/// What a renderer that draws everything shows of `scene` with the sources as they are now.
fn whole_redraw(context: &elg_render::gpu::GpuContext, scene: &Scene) -> Vec<u8> {
    let mut frames = FrameRenderer::new();

    frames.set_full_redraw(true);
    frames.render(context, scene);

    frames.image().unwrap().read_pixels(context)
}

#[test]
fn a_new_frame_of_a_source_is_drawn_even_when_the_scene_is_the_same() {
    let Some(context) = context() else { return };
    let feed = Feed::new();

    feed.show_grey((4, 2), 1, &[30, 90]);

    let scene = window(vec![video(
        &feed,
        Rect::new(2.0, 2.0, 32.0, 16.0),
        WHOLE,
        1.0,
        None,
    )]);
    let mut frames = FrameRenderer::new();

    frames.render(&context, &scene);

    // A frame arrives; the scene, built before it, still has the old version.
    feed.show_grey((4, 2), 2, &[200, 235]);

    assert!(matches!(
        frames.render(&context, &scene),
        elg_render::gpu::FrameOutcome::Drawn(_)
    ));

    let drawn = frames.image().unwrap().read_pixels(&context);

    assert!(largest_gap(&drawn, &whole_redraw(&context, &scene)) <= 1);

    // And with nothing new it draws nothing.
    assert_eq!(
        frames.render(&context, &scene),
        elg_render::gpu::FrameOutcome::NoDamage
    );
}

#[test]
fn a_new_frame_is_all_drawn_when_another_change_damages_only_part_of_the_picture() {
    let Some(context) = context() else { return };
    let feed = Feed::new();

    feed.show_grey((4, 2), 1, &[30]);

    let picture = |small: bool| {
        let mut commands = vec![video(
            &feed,
            Rect::new(2.0, 2.0, 32.0, 16.0),
            WHOLE,
            1.0,
            None,
        )];

        if small {
            commands.push(rect(
                Rect::new(2.0, 2.0, 6.0, 6.0),
                CornerRadii::default(),
                Color::new(1.0, 0.0, 0.0, 1.0),
            ));
        }

        window(commands)
    };

    let mut frames = FrameRenderer::new();

    frames.render(&context, &picture(false));

    // A red square appears over a corner of the picture, and the picture has a new frame that the
    // scene, built before it, does not know of.
    let next = picture(true);

    feed.show_grey((4, 2), 2, &[235]);

    frames.render(&context, &next);

    let drawn = frames.image().unwrap().read_pixels(&context);

    assert!(largest_gap(&drawn, &whole_redraw(&context, &next)) <= 1);
}

#[test]
fn a_new_frame_in_a_scroll_view_is_drawn_in_the_tiles_that_hold_it() {
    let Some(context) = context() else { return };
    let feed = Feed::new();

    feed.show_grey((4, 2), 1, &[30]);

    let scroll = || {
        window(vec![Command::Scroll(Scroll {
            id: 3,
            viewport: Rect::new(0.0, 0.0, 40.0, 20.0),
            offset: Point::new(0.0, 0.0),
            children: vec![video(
                &feed,
                Rect::new(2.0, 2.0, 32.0, 16.0),
                WHOLE,
                1.0,
                None,
            )],
        })])
    };

    let mut frames = FrameRenderer::new();

    // The scene is built once; the frame arrives after.
    let next = scroll();

    frames.render(&context, &next);

    feed.show_grey((4, 2), 2, &[235]);

    frames.render(&context, &next);

    let drawn = frames.image().unwrap().read_pixels(&context);

    assert!(largest_gap(&drawn, &whole_redraw(&context, &next)) <= 1);

    // The picture is gone: the next frame shows the window without it.
    feed.clear();

    frames.render(&context, &next);

    let empty = frames.image().unwrap().read_pixels(&context);

    assert!(largest_gap(&empty, &whole_redraw(&context, &next)) <= 1);
}

#[test]
fn video_in_a_rectangle_of_no_size_or_no_end_is_not_drawn() {
    let feed = Feed::new();

    feed.show_grey((4, 4), 1, &[100]);

    let odd = |rect: Rect| {
        let scene = big_scene(vec![video(&feed, rect, WHOLE, 1.0, Some(ContentMode::Fit))]);

        instances(&planned(&scene)).len()
    };

    assert_eq!(odd(Rect::new(0.0, 0.0, f32::INFINITY, 50.0)), 0);
    assert_eq!(odd(Rect::new(0.0, 0.0, 50.0, f32::NAN)), 0);
    assert_eq!(odd(Rect::new(0.0, 0.0, 0.0, 50.0)), 0);
    assert_eq!(odd(Rect::new(0.0, 0.0, 50.0, 50.0)), 1);
}
