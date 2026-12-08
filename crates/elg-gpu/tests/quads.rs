//! Rectangles, gradients, borders, shadows and clips, checked against values worked out by hand.
//!
//! Pixels are read back as sRGB-encoded bytes. Shaders output premultiplied linear colour and the
//! target encodes it, so white over black is 255, and 50% white over black is 188 (linear 0.5).

use elg_display::{BoxShadowCommand, Clip, Command, RectCommand, Scene};
use elg_geometry::{CornerRadii, Rect, Size};
use elg_gpu::{EffectsSetting, GpuContext, GpuOptions, Renderer, Target};
use elg_paint::{Color, LinearGradient, ShapeStyle, Stops, UnitPoint};

fn context() -> Option<GpuContext> {
    // ELG_GPU_SOFTWARE=1 runs on the CPU adapter; these tests check full effects either way.
    match GpuContext::new(GpuOptions {
        effects: EffectsSetting::Full,
        ..GpuOptions::from_env()
    }) {
        Ok(context) => {
            eprintln!("adapter: {} ({:?})", context.info().name, context.kind());
            Some(context)
        }
        Err(error) => {
            eprintln!("skipping: {error}");
            None
        }
    }
}

fn rect(rect: Rect, radii: CornerRadii, fill: impl Into<ShapeStyle>) -> Command {
    Command::Rect(RectCommand {
        rect,
        radii,
        fill: fill.into(),
        border: Color::CLEAR,
        border_width: 0.0,
    })
}

fn scene(width: u32, height: u32, commands: Vec<Command>) -> Scene {
    Scene {
        size: Size::new(width as f32, height as f32),
        scale: 1.0,
        background: Color::BLACK,
        commands,
    }
}

struct Frame {
    pixels: Vec<u8>,
    width: usize,
}

impl Frame {
    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }
}

fn draw(context: &GpuContext, scene: &Scene) -> Frame {
    let (w, h) = (scene.size.width as u32, scene.size.height as u32);
    let target = Target::offscreen(context, w, h);
    let report = Renderer::new().render(context, scene, &target);
    assert_eq!(report.unsupported, 0);
    let frame = Frame {
        pixels: target.read_pixels(context),
        width: w as usize,
    };
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
    frame
}

fn near(actual: u8, expected: u8, tolerance: u8) -> bool {
    actual.abs_diff(expected) <= tolerance
}

#[test]
fn a_rectangle_covers_its_pixels_and_leaves_the_rest_alone() {
    let Some(context) = context() else { return };
    let s = scene(
        8,
        8,
        vec![rect(
            Rect::new(2.0, 2.0, 4.0, 4.0),
            CornerRadii::default(),
            Color::WHITE,
        )],
    );
    let frame = draw(&context, &s);
    assert_eq!(frame.at(3, 3), [255, 255, 255, 255]);
    assert_eq!(frame.at(0, 0), [0, 0, 0, 255]);
    assert_eq!(frame.at(1, 3), [0, 0, 0, 255]);
    assert_eq!(frame.at(6, 3), [0, 0, 0, 255]);
}

#[test]
fn an_edge_through_a_pixel_covers_it_in_proportion() {
    let Some(context) = context() else { return };
    // The edge at x = 2.5 covers half of pixel 2; half coverage of white is 0.5 linear, which is 188.
    let s = scene(
        8,
        4,
        vec![rect(
            Rect::new(2.5, 0.0, 4.0, 4.0),
            CornerRadii::default(),
            Color::WHITE,
        )],
    );
    let frame = draw(&context, &s);
    assert!(near(frame.at(2, 2)[0], 188, 3), "{:?}", frame.at(2, 2));
    assert_eq!(frame.at(3, 2)[0], 255);
    assert_eq!(frame.at(1, 2)[0], 0);
}

#[test]
fn rounded_corners_leave_the_corner_pixel_empty() {
    let Some(context) = context() else { return };
    let s = scene(
        16,
        16,
        vec![rect(
            Rect::new(0.0, 0.0, 16.0, 16.0),
            CornerRadii::all(8.0),
            Color::WHITE,
        )],
    );
    let frame = draw(&context, &s);
    assert_eq!(frame.at(0, 0)[0], 0);
    assert_eq!(frame.at(8, 8)[0], 255);
    assert!(
        frame.at(8, 0)[0] > 200,
        "the middle of the top edge is inside the circle"
    );
}

#[test]
fn a_translucent_fill_blends_in_linear_light() {
    let Some(context) = context() else { return };
    let s = scene(
        4,
        4,
        vec![rect(
            Rect::new(0.0, 0.0, 4.0, 4.0),
            CornerRadii::default(),
            Color::WHITE.with_alpha(0.5),
        )],
    );
    let frame = draw(&context, &s);
    assert!(near(frame.at(1, 1)[0], 188, 2), "{:?}", frame.at(1, 1));
}

#[test]
fn a_border_is_drawn_inside_the_edge() {
    let Some(context) = context() else { return };
    let command = Command::Rect(RectCommand {
        rect: Rect::new(0.0, 0.0, 10.0, 10.0),
        radii: CornerRadii::default(),
        fill: ShapeStyle::Color(Color::CLEAR),
        border: Color::rgb(1.0, 0.0, 0.0),
        border_width: 2.0,
    });
    let frame = draw(&context, &scene(10, 10, vec![command]));
    assert_eq!(frame.at(0, 5), [255, 0, 0, 255]);
    assert_eq!(frame.at(1, 5), [255, 0, 0, 255]);
    assert_eq!(frame.at(2, 5), [0, 0, 0, 255]);
    assert_eq!(frame.at(5, 5), [0, 0, 0, 255]);
}

#[test]
fn a_gradient_mixes_stops_in_srgb() {
    let Some(context) = context() else { return };
    let gradient = ShapeStyle::Linear(LinearGradient {
        stops: Stops::evenly(&[Color::BLACK, Color::WHITE]),
        start: UnitPoint::LEADING,
        end: UnitPoint::TRAILING,
    });
    let s = scene(
        100,
        4,
        vec![rect(
            Rect::new(0.0, 0.0, 100.0, 4.0),
            CornerRadii::default(),
            gradient,
        )],
    );
    let frame = draw(&context, &s);
    // Pixel centres sit at x + 0.5, so pixel 49 is exactly half way: sRGB 0.5, about 128.
    assert!(near(frame.at(49, 1)[0], 128, 3), "{:?}", frame.at(49, 1));
    assert!(frame.at(10, 1)[0] < frame.at(50, 1)[0] && frame.at(50, 1)[0] < frame.at(90, 1)[0]);
    assert!(frame.at(0, 1)[0] < 8 && frame.at(99, 1)[0] > 247);
}

#[test]
fn a_clip_limits_what_is_drawn_and_a_circle_clip_rounds_it() {
    let Some(context) = context() else { return };
    let clip = Command::Clip(Clip {
        rect: Rect::new(0.0, 0.0, 8.0, 16.0),
        radii: CornerRadii::default(),
        children: vec![rect(
            Rect::new(0.0, 0.0, 16.0, 16.0),
            CornerRadii::default(),
            Color::WHITE,
        )],
    });
    let frame = draw(&context, &scene(16, 16, vec![clip]));
    assert_eq!(frame.at(4, 8)[0], 255);
    assert_eq!(frame.at(12, 8)[0], 0);

    let round = Command::Clip(Clip {
        rect: Rect::new(0.0, 0.0, 16.0, 16.0),
        radii: CornerRadii::all(8.0),
        children: vec![rect(
            Rect::new(0.0, 0.0, 16.0, 16.0),
            CornerRadii::default(),
            Color::WHITE,
        )],
    });
    let frame = draw(&context, &scene(16, 16, vec![round]));
    assert_eq!(frame.at(0, 0)[0], 0);
    assert_eq!(frame.at(8, 8)[0], 255);
}

#[test]
fn a_box_shadow_is_half_strength_at_the_edge_and_fades_outward() {
    let Some(context) = context() else { return };
    let shadow = Command::BoxShadow(BoxShadowCommand {
        rect: Rect::new(32.0, 8.0, 64.0, 48.0),
        radii: CornerRadii::default(),
        color: Color::WHITE,
        radius: 12.0,
    });
    let frame = draw(&context, &scene(128, 64, vec![shadow]));
    // Half way up the left edge a Gaussian edge is half strength: 0.5 linear is 188.
    assert!(near(frame.at(32, 32)[0], 188, 6), "{:?}", frame.at(32, 32));
    assert_eq!(frame.at(64, 32)[0], 255);
    assert!(frame.at(20, 32)[0] < frame.at(28, 32)[0]);
    assert_eq!(frame.at(0, 32)[0], 0);
}

#[test]
fn no_pipeline_exists_before_the_first_frame() {
    let Some(context) = context() else { return };
    let renderer = Renderer::new();
    assert!(!renderer.has_quad_pipeline());
    let target = Target::offscreen(&context, 4, 4);
    renderer.render(&context, &scene(4, 4, vec![]), &target);
    assert!(renderer.has_quad_pipeline());
}
