//! Views drawn by the renderer: what `build_frame` makes is rendered by elg-gpu and its pixels are
//! looked at, so that what the command tests take for granted about how the renderer reads layers,
//! masks, clips and paths is checked on screen. It needs an adapter: run with `ELG_GPU_SOFTWARE=1`
//! where there is none but the CPU one.

use elg_geometry::{Alignment, FillRule, Path, Point, Size, StrokeStyle};
use elg_gpu::{EffectsSetting, GpuContext, GpuOptions, Renderer, Target};
use elg_paint::{Color, linear_to_srgb, srgb_to_linear};
use elg_ui::{
    DecorationExt, EffectsExt, EnvironmentValues, IntoShape, IntoView, Mount, Rectangle, Shape,
    ShapeExt, ThemeColor, TreeRef, VStack, View, ViewExt, build_frame,
};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 48;

fn context() -> Option<GpuContext> {
    match GpuContext::new(GpuOptions {
        effects: EffectsSetting::Full,
        ..GpuOptions::from_env()
    }) {
        Ok(context) => Some(context),
        Err(error) => {
            assert!(
                std::env::var("ELG_GPU_REQUIRED").is_err(),
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");

            None
        }
    }
}

struct Pixels {
    data: Vec<u8>,
}

impl Pixels {
    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * WIDTH as usize + x) * 4;

        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }
}

/// The view in a window of 64 by 48, on the theme's background, as the app draws it.
fn render(context: &GpuContext, view: &View) -> Pixels {
    let tree = TreeRef::new();
    let environment = EnvironmentValues::new();
    let background = environment.color(ThemeColor::Background);
    let mounted = Mount::new(&tree, view, environment);
    let frame = build_frame(
        &tree,
        mounted.root(),
        Size::new(WIDTH as f32, HEIGHT as f32),
        1.0,
        background,
    );

    let target = Target::offscreen(context, WIDTH, HEIGHT);
    let report = Renderer::new().render(context, &frame.scene, &target);

    assert_eq!(report.unsupported, 0);

    let pixels = Pixels {
        data: target.read_pixels(context),
    };

    assert_eq!(
        context.errors().count(),
        0,
        "the device reported {:?}",
        context.errors().first()
    );

    pixels
}

fn rgb(color: Color) -> [u8; 3] {
    [
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
    ]
}

#[track_caller]
fn assert_colour(pixels: &Pixels, x: usize, y: usize, expected: [u8; 3], what: &str) {
    let got = pixels.at(x, y);

    assert!(
        (0..3).all(|i| got[i].abs_diff(expected[i]) <= 4),
        "{what}: the pixel at ({x}, {y}) is {got:?}, not {expected:?}"
    );
}

fn red() -> Color {
    Color::hex(0xFF3B30)
}

fn blue() -> Color {
    Color::hex(0x0A84FF)
}

fn background() -> [u8; 3] {
    rgb(Color::hex(0xF5F5F7))
}

/// A colour mixed with the background in linear light, as the renderer blends.
fn over_background(color: Color, opacity: f32) -> [u8; 3] {
    let bg = Color::hex(0xF5F5F7);
    let mix = |c: f32, b: f32| {
        let linear = srgb_to_linear(c) * opacity + srgb_to_linear(b) * (1.0 - opacity);

        (linear_to_srgb(linear) * 255.0).round() as u8
    };

    [mix(color.r, bg.r), mix(color.g, bg.g), mix(color.b, bg.b)]
}

#[test]
fn a_filled_rectangle_is_its_fill_in_the_middle_and_the_background_outside() {
    let Some(context) = context() else {
        return;
    };
    let pixels = render(&context, &Rectangle.fill(red()).frame(40.0, 20.0));

    // 40 by 20 at the middle of 64 by 48: from (12, 14) to (52, 34).
    assert_colour(&pixels, 32, 24, rgb(red()), "inside");
    assert_colour(&pixels, 5, 24, background(), "left of it");
    assert_colour(&pixels, 32, 5, background(), "above it");
}

#[test]
fn a_corner_radius_leaves_the_corner_to_the_background() {
    let Some(context) = context() else {
        return;
    };
    let view = Rectangle.fill(red()).frame(40.0, 40.0).corner_radius(10.0);
    let pixels = render(&context, &view);

    // The square is from (12, 4) to (52, 44).
    assert_colour(&pixels, 32, 24, rgb(red()), "inside");
    assert_colour(&pixels, 13, 5, background(), "the corner");
    assert_colour(&pixels, 22, 5, rgb(red()), "along the top, past the corner");
}

#[test]
fn two_shapes_at_half_opacity_blend_with_what_is_behind() {
    let Some(context) = context() else {
        return;
    };
    let view = VStack::new()
        .spacing(0.0)
        .child(Rectangle.fill(red()).frame(40.0, 10.0))
        .child(Rectangle.fill(blue()).frame(40.0, 10.0))
        .opacity(0.5);
    let pixels = render(&context, &view);

    // The two are from y = 14 to y = 34, the first 10 high.
    assert_colour(&pixels, 32, 18, over_background(red(), 0.5), "the upper");
    assert_colour(&pixels, 32, 30, over_background(blue(), 0.5), "the lower");
    assert_colour(&pixels, 5, 18, background(), "beside them");
}

#[test]
fn a_mask_shows_the_content_only_where_it_is_opaque() {
    let Some(context) = context() else {
        return;
    };
    let view = Rectangle
        .fill(red())
        .frame(40.0, 20.0)
        .mask(Rectangle.fill(Color::WHITE).frame(20.0, 20.0));
    let pixels = render(&context, &view);

    // The content is from x = 12 to 52, the mask from x = 22 to 42.
    assert_colour(&pixels, 32, 24, rgb(red()), "under the mask");
    assert_colour(&pixels, 15, 24, background(), "masked out on the left");
    assert_colour(&pixels, 48, 24, background(), "masked out on the right");
}

#[test]
fn a_path_clip_leaves_what_is_outside_the_path_to_the_background() {
    let Some(context) = context() else {
        return;
    };
    let triangle = Shape::custom(
        |r| {
            let mut path = Path::new();

            path.move_to(Point::new(r.width / 2.0, 0.0))
                .line_to(Point::new(r.width, r.height))
                .line_to(Point::new(0.0, r.height))
                .close();

            path
        },
        FillRule::NonZero,
    );
    let view = Rectangle.fill(red()).frame(40.0, 40.0).clip_shape(triangle);
    let pixels = render(&context, &view);

    // The box is from (12, 4) to (52, 44), the point of the triangle at the top.
    assert_colour(&pixels, 32, 36, rgb(red()), "inside, low");
    assert_colour(&pixels, 15, 7, background(), "top left corner");
    assert_colour(&pixels, 49, 7, background(), "top right corner");
}

#[test]
fn a_dashed_line_covers_the_dashes_and_not_the_gaps_or_the_inside() {
    let Some(context) = context() else {
        return;
    };
    let view = Rectangle
        .into_shape()
        .stroke_styled(
            red(),
            StrokeStyle {
                width: 4.0,
                dash: vec![10.0, 10.0],
                ..StrokeStyle::default()
            },
        )
        .frame(40.0, 40.0);
    let pixels = render(&context, &view);

    // The top edge is at y = 4, from x = 12: drawn for 10, then not for 10.
    assert_colour(&pixels, 17, 4, rgb(red()), "a dash");
    assert_colour(&pixels, 27, 4, background(), "a gap");
    assert_colour(&pixels, 32, 24, background(), "inside");
}

#[test]
fn a_shadow_darkens_beneath_a_shape_and_leaves_the_far_background() {
    let Some(context) = context() else {
        return;
    };
    let shadow = elg_paint::Shadow {
        color: Color::BLACK.with_alpha(0.6),
        radius: 6.0,
        x: 0.0,
        y: 3.0,
        spread: 0.0,
    };
    let view = Shape::rounded_rectangle(4.0)
        .fill(Color::WHITE)
        .frame(30.0, 20.0)
        .shadow(shadow);
    let pixels = render(&context, &view);

    // The shape is from (17, 14) to (47, 34): white inside; just below it the shadow darkens the
    // background, and far from it the background is untouched.
    assert_colour(&pixels, 32, 24, [255, 255, 255], "the shape");
    assert!(pixels.at(32, 37)[0] < 220, "{:?}", pixels.at(32, 37));
    assert_colour(&pixels, 2, 2, background(), "far away");
}

#[test]
fn a_background_view_is_drawn_behind_and_an_overlay_in_front() {
    let Some(context) = context() else {
        return;
    };
    let content = Rectangle.fill(red()).frame(20.0, 20.0);
    let behind = content.clone().background(blue()).frame(40.0, 40.0);
    let in_front = content
        .overlay_aligned(
            Rectangle.fill(blue()).frame(10.0, 10.0),
            Alignment::TOP_LEADING,
        )
        .frame(40.0, 40.0);

    // A background is the content's size: the red is drawn over the blue it is the size of.
    let behind = render(&context, &behind);

    assert_colour(&behind, 32, 24, rgb(red()), "content over its background");

    // An overlay at the top leading corner of the content (22, 14) is drawn over it.
    let front = render(&context, &in_front.into_view());

    assert_colour(&front, 25, 17, rgb(blue()), "the overlay");
    assert_colour(&front, 38, 30, rgb(red()), "the rest of the content");
}
