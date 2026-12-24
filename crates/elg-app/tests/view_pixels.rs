//! Views drawn by the renderer: what `build_frame` makes is rendered by elg-render and its pixels are
//! looked at, so that what the command tests take for granted about how the renderer reads layers,
//! masks, clips and paths is checked on screen. It needs an adapter: run with `ELG_GPU_SOFTWARE=1`
//! where there is none but the CPU one.

use elg_geometry::{Alignment, FillRule, Path, Point, Size, StrokeStyle};
use elg_paint::{Color, linear_to_srgb, srgb_to_linear};
use elg_render::gpu::{EffectsSetting, GpuContext, GpuOptions, Renderer, Target};
use elg_ui::{
    DecorationExt, EffectsExt, EnvironmentValues, HStack, IntoShape, IntoView, Mount, Rectangle,
    ScrollView, Shape, ShapeExt, ThemeColor, TreeRef, VStack, View, ViewExt, build_frame,
};

mod common;

use common::test_fonts;

const WIDTH: u32 = 64;
const HEIGHT: u32 = 48;

fn context() -> Option<GpuContext> {
    context_with(EffectsSetting::Full)
}

fn context_with(effects: EffectsSetting) -> Option<GpuContext> {
    match GpuContext::new(GpuOptions {
        effects,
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
    render_with(context, view, EnvironmentValues::new(), None)
}

fn render_with(
    context: &GpuContext,
    view: &View,
    environment: EnvironmentValues,
    fonts: Option<elg_ui::Fonts>,
) -> Pixels {
    let tree = TreeRef::new();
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
    let mut renderer = Renderer::new();

    if let Some(fonts) = fonts {
        renderer.set_fonts(fonts.library().clone());
    }

    let report = renderer.render(context, &frame.scene, &target);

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
fn a_mask_of_text_shows_the_content_where_the_glyphs_are() {
    let Some(context) = context() else {
        return;
    };
    let fonts = test_fonts();
    let mut environment = EnvironmentValues::new();

    environment.set::<elg_ui::FontsKey>(Some(fonts.clone()));

    let view = Rectangle
        .fill(red())
        .frame(60.0, 40.0)
        .mask(elg_ui::Text::new("MMMM").font(elg_ui::Font::platform(30.0, elg_ui::Weight::Bold)));
    let pixels = render_with(&context, &view, environment, Some(fonts));

    let reds = (0..WIDTH as usize)
        .flat_map(|x| (0..HEIGHT as usize).map(move |y| (x, y)))
        .filter(|(x, y)| {
            let pixel = pixels.at(*x, *y);

            pixel[0] > 200 && pixel[1] < 120 && pixel[2] < 120
        })
        .count();

    assert!(reds > 100, "only {reds} pixels show the content");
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

#[test]
fn a_rotated_view_is_drawn_turned_about_its_centre_where_it_was_laid_out_around() {
    let Some(context) = context() else {
        return;
    };
    // 40 by 10, at (12, 19) to (52, 29): turned a quarter, it is 10 by 40 about (32, 24).
    let view = Rectangle
        .fill(red())
        .frame(40.0, 10.0)
        .rotation_effect(90.0);
    let pixels = render(&context, &view);

    assert_colour(&pixels, 32, 24, rgb(red()), "the middle");
    assert_colour(&pixels, 32, 8, rgb(red()), "above it, where the end now is");
    assert_colour(&pixels, 32, 40, rgb(red()), "below it");
    assert_colour(&pixels, 48, 24, background(), "where the end was");
    assert_colour(&pixels, 16, 24, background(), "and the other end");
}

#[test]
fn a_scaled_view_is_drawn_bigger_about_its_centre() {
    let Some(context) = context() else {
        return;
    };
    // 20 by 10 at (22, 19) to (42, 29), twice as big about (32, 24): (12, 14) to (52, 34).
    let view = Rectangle.fill(red()).frame(20.0, 10.0).scale_effect(2.0);
    let pixels = render(&context, &view);

    assert_colour(&pixels, 14, 24, rgb(red()), "where it grew to");
    assert_colour(&pixels, 50, 24, rgb(red()), "and the other side");
    assert_colour(&pixels, 32, 16, rgb(red()), "above");
    assert_colour(&pixels, 8, 24, background(), "outside it");
}

#[test]
fn an_uneven_scale_is_drawn_through_a_layer() {
    let Some(context) = context() else {
        return;
    };
    // 20 by 20, three times as wide and half as tall about (32, 24): (2, 19) to (62, 29).
    let view = Rectangle
        .fill(red())
        .frame(20.0, 20.0)
        .scale_effect_xy(3.0, 0.5);
    let pixels = render(&context, &view);

    assert_colour(&pixels, 6, 24, rgb(red()), "the far left");
    assert_colour(&pixels, 58, 24, rgb(red()), "the far right");
    assert_colour(&pixels, 32, 16, background(), "above, where it was");
    assert_colour(&pixels, 32, 33, background(), "below, where it was");
}

#[test]
fn a_filter_changes_the_colour_of_what_is_drawn_and_not_what_is_behind() {
    let Some(context) = context() else {
        return;
    };
    let view = Rectangle.fill(red()).frame(40.0, 20.0).color_invert();
    let pixels = render(&context, &view);
    let inverted = [
        255 - rgb(red())[0],
        255 - rgb(red())[1],
        255 - rgb(red())[2],
    ];

    assert_colour(&pixels, 32, 24, inverted, "inside");
    assert_colour(&pixels, 5, 24, background(), "outside");

    // And on a layer, for what is not one filled shape.
    let view = Rectangle
        .fill(red())
        .frame(40.0, 20.0)
        .opacity(0.9)
        .compositing_group()
        .grayscale(1.0);
    let pixels = render(&context, &view);
    let middle = pixels.at(32, 24);

    assert!(middle[0].abs_diff(middle[1]) <= 6 && middle[1].abs_diff(middle[2]) <= 6);
}

#[test]
fn a_blend_mode_combines_with_what_is_behind() {
    let Some(context) = context() else {
        return;
    };
    // Black multiplied with anything is black, and white leaves it alone.
    let view = Rectangle
        .fill(Color::BLACK)
        .frame(40.0, 20.0)
        .blend_mode(elg_paint::BlendMode::Multiply);
    let pixels = render(&context, &view);

    assert_colour(&pixels, 32, 24, [0, 0, 0], "black multiplied");

    let view = Rectangle
        .fill(Color::WHITE)
        .frame(40.0, 20.0)
        .blend_mode(elg_paint::BlendMode::Multiply);
    let pixels = render(&context, &view);

    assert_colour(&pixels, 32, 24, background(), "white multiplied");
}

#[test]
fn a_blur_spreads_a_shape_past_its_edge_and_softens_it() {
    let Some(context) = context() else {
        return;
    };
    let view = Rectangle.fill(Color::BLACK).frame(30.0, 20.0).blur(8.0);
    let pixels = render(&context, &view);

    // The shape is from (17, 14) to (47, 34). Past its edge there is some of it now.
    assert!(pixels.at(15, 24)[0] < background()[0] - 4);
    assert!(
        pixels.at(32, 24)[0] > 0,
        "the middle is no longer black through"
    );
    assert_colour(&pixels, 2, 24, background(), "far away");
}

#[test]
fn a_positive_rotation_turns_clockwise_about_the_anchor() {
    let Some(context) = context() else {
        return;
    };
    // 40 by 10 at (12, 19), turned a quarter about its top left corner: the end that pointed
    // right now points down, and the edge that was below now lies to the left.
    let view = Rectangle
        .fill(red())
        .frame(40.0, 10.0)
        .rotation_effect_with(90.0, |options| {
            options.anchor(elg_paint::UnitPoint::new(0.0, 0.0))
        });
    let pixels = render(&context, &view);

    assert_colour(
        &pixels,
        7,
        40,
        rgb(red()),
        "down along the left of the corner",
    );
    assert_colour(&pixels, 30, 24, background(), "where it was");
    assert_colour(&pixels, 7, 8, background(), "and not up");
}

#[test]
fn a_views_blur_is_not_drawn_with_fewer_effects() {
    let Some(context) = context_with(EffectsSetting::Fewer) else {
        return;
    };
    let view = Rectangle.fill(Color::BLACK).frame(30.0, 20.0).blur(8.0);
    let pixels = render(&context, &view);

    // The shape is from (17, 14) to (47, 34), as sharp as without the blur.
    assert_colour(&pixels, 32, 24, [0, 0, 0], "inside");
    assert_colour(&pixels, 15, 24, background(), "just outside");
}

#[test]
fn text_is_drawn_in_the_foreground_colour_where_its_glyphs_are() {
    let Some(context) = context() else {
        return;
    };
    let fonts = test_fonts();
    let mut environment = EnvironmentValues::new();

    environment.set::<elg_ui::FontsKey>(Some(fonts.clone()));

    let view = elg_ui::Text::new("MMMM")
        .font(elg_ui::Font::platform(30.0, elg_ui::Weight::Bold))
        .foreground_style(red())
        .into_view();
    let pixels = render_with(&context, &view, environment, Some(fonts));

    // Four bold capitals at 30 points are about 100 wide: they cover the middle of the window.
    let reds = (0..WIDTH as usize)
        .flat_map(|x| (0..HEIGHT as usize).map(move |y| (x, y)))
        .filter(|(x, y)| {
            let pixel = pixels.at(*x, *y);

            pixel[0] > 200 && pixel[1] < 120 && pixel[2] < 120
        })
        .count();

    assert!(reds > 200, "only {reds} pixels are the colour of the text");
    assert_colour(&pixels, 1, 1, background(), "outside the text");
}

#[test]
fn a_button_is_drawn_as_a_rounded_fill_with_its_label_on_it() {
    let Some(context) = context() else {
        return;
    };
    let fonts = test_fonts();
    let mut environment = EnvironmentValues::new();

    environment.set::<elg_ui::FontsKey>(Some(fonts.clone()));

    let view = elg_ui::IntoView::into_view(elg_ui::Button::new("Save", || {}));
    let pixels = render_with(&context, &view, environment, Some(fonts));

    // 62.77 by 34.43, in the middle of 64 by 48: the fill is the accent in the padding, and the
    // label is white on it.
    assert_colour(&pixels, 4, 24, [0, 102, 255], "the padding");
    assert_colour(&pixels, 32, 5, background(), "above the button");

    let whites = (8..56_usize)
        .flat_map(|x| (14..34_usize).map(move |y| (x, y)))
        .filter(|(x, y)| pixels.at(*x, *y)[0] > 230)
        .count();

    assert!(whites > 40, "only {whites} pixels of the label are light");
}

#[test]
fn a_corner_radius_holds_when_a_clip_is_nested_in_it() {
    let Some(context) = context() else {
        return;
    };
    let square = Rectangle.fill(red()).frame(40.0, 40.0);
    let plain = render(&context, &square.clone().clipped().corner_radius(14.0));
    let rounder = render(&context, &square.corner_radius(4.0).corner_radius(14.0));

    // The square is from (12, 4) to (52, 44).
    assert_colour(
        &plain,
        13,
        5,
        background(),
        "the corner, inside a plain clip",
    );
    assert_colour(
        &rounder,
        13,
        5,
        background(),
        "the corner, inside a smaller radius",
    );
    assert_colour(&rounder, 32, 24, rgb(red()), "the middle");
}

#[test]
fn a_square_clip_over_part_of_a_rounded_clip_keeps_its_rounded_corner() {
    let Some(context) = context() else {
        return;
    };
    let half = Rectangle.fill(red()).frame(20.0, 40.0).clipped();
    let view = HStack::new()
        .spacing(0.0)
        .child(half)
        .child(Rectangle.fill(red()).frame(20.0, 40.0))
        .corner_radius(14.0);
    let pixels = render(&context, &view);

    // The row is from (12, 4) to (52, 44); the left half is its own square clip.
    assert_colour(
        &pixels,
        13,
        5,
        background(),
        "the corner, under the half's square clip",
    );
    assert_colour(&pixels, 32, 24, rgb(red()), "the middle");
}

#[test]
fn a_scroll_view_with_a_corner_radius_is_cut_at_its_corners() {
    let Some(context) = context() else {
        return;
    };
    let content = Rectangle.fill(red()).frame(40.0, 120.0);
    let view = ScrollView::new(content)
        .frame(40.0, 40.0)
        .corner_radius(14.0);
    let pixels = render(&context, &view);

    // The scroll view is from (12, 4) to (52, 44).
    assert_colour(&pixels, 13, 5, background(), "the corner");
    assert_colour(&pixels, 32, 24, rgb(red()), "the middle");
}

#[test]
fn a_scroll_view_inset_in_a_rounded_card_leaves_the_cards_corner_to_the_card() {
    let Some(context) = context() else {
        return;
    };
    let content = Rectangle.fill(red()).frame(40.0, 120.0);
    let view = ScrollView::new(content)
        .frame(40.0, 40.0)
        .background(blue())
        .corner_radius(14.0);
    let pixels = render(&context, &view);

    assert_colour(&pixels, 13, 5, background(), "the corner of the card");
    assert_colour(&pixels, 32, 24, rgb(red()), "the middle");
}

#[test]
fn the_same_rectangle_clipped_twice_keeps_the_enclosing_radius_as_the_c_plus_plus_does() {
    let Some(context) = context() else {
        return;
    };
    let view = Rectangle
        .fill(red())
        .frame(40.0, 40.0)
        .corner_radius(14.0)
        .corner_radius(4.0);
    let pixels = render(&context, &view);

    // The square is from (12, 4) to (52, 44): (14, 6) is inside a corner of 4 and outside one of 14.
    assert_colour(&pixels, 14, 6, rgb(red()), "inside the enclosing radius");
    assert_colour(&pixels, 32, 24, rgb(red()), "the middle");
}

#[test]
fn a_skewed_view_shears_about_its_centre() {
    let Some(context) = context() else {
        return;
    };
    // 20 by 20 centred at (32, 24): (22, 14) to (42, 34).
    // Skewing X by 45 degrees about (32, 24) maps y = 16 (dy = -8) by dx = -8 to x = [14..34],
    // and y = 32 (dy = +8) by dx = +8 to x = [30..50].
    let view = Rectangle.fill(red()).frame(20.0, 20.0).skew_x(45.0);
    let pixels = render(&context, &view);

    assert_colour(&pixels, 32, 24, rgb(red()), "the centre stays put");
    assert_colour(&pixels, 18, 16, rgb(red()), "top shifts left");
    assert_colour(&pixels, 46, 32, rgb(red()), "bottom shifts right");
    assert_colour(&pixels, 38, 16, background(), "old top-right is empty");
    assert_colour(&pixels, 24, 32, background(), "old bottom-left is empty");
}

#[test]
fn a_flipped_view_mirrors_its_content_horizontally() {
    let Some(context) = context() else {
        return;
    };
    // Left half red, right half blue inside a 40 by 20 box centred at (32, 24).
    // Flipped horizontally: left half becomes blue, right half becomes red.
    let view = HStack::new()
        .spacing(0.0)
        .child(Rectangle.fill(red()).frame(20.0, 20.0))
        .child(Rectangle.fill(blue()).frame(20.0, 20.0))
        .flip_horizontal();
    let pixels = render(&context, &view);

    assert_colour(&pixels, 22, 24, rgb(blue()), "left side is now blue");
    assert_colour(&pixels, 42, 24, rgb(red()), "right side is now red");
}
