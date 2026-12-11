//! Blurs are Gaussians of half their radius times the scale, within 4/255 of the exact answer.
//!
//! The oracle is exact: a black rectangle on the pixel grid, each pixel a square blurred by a
//! Gaussian of `sigma` pixels, worked out in linear light and sRGB-encoded.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Rect, Size};
use elg_paint::Color;
use elg_render::display::{Command, Layer};
use elg_render::gpu::{Renderer, Target};

fn erfc(x: f64) -> f64 {
    // Abramowitz and Stegun 7.1.26 is only good to 1.5e-7, plenty for a check within 4/255.
    let t = 1.0 / (1.0 + 0.3275911 * x.abs());
    let poly = t
        * (0.254829592
            + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    let erf = 1.0 - poly * (-x * x).exp();
    1.0 - if x >= 0.0 { erf } else { -erf }
}

fn gaussian_between(c: f64, lo: f64, hi: f64, sigma: f64) -> f64 {
    if sigma <= 0.0 {
        return if c > lo && c < hi { 1.0 } else { 0.0 };
    }
    let below = |x: f64| 0.5 * erfc(-(x - c) / (sigma * std::f64::consts::SQRT_2));
    below(hi) - below(lo)
}

fn gaussian_share(c: f64, lo: f64, hi: f64, sigma: f64) -> f64 {
    let (first, last) = (lo.floor(), hi.floor());
    if first == last {
        return (hi - lo) * gaussian_between(c, first, first + 1.0, sigma);
    }
    (first + 1.0 - lo) * gaussian_between(c, first, first + 1.0, sigma)
        + gaussian_between(c, first + 1.0, last, sigma)
        + (hi - last) * gaussian_between(c, last, last + 1.0, sigma)
}

fn to_srgb_byte(linear: f64) -> i32 {
    let v = if linear <= 0.0031308 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (v.clamp(0.0, 1.0) * 255.0).round() as i32
}

/// How a black rectangle, blurred by `sigma` pixels, covers pixel `(x, y)`.
fn blurred_cover(rect: Rect, sigma: f64, x: usize, y: usize) -> f64 {
    let d = f64::from;
    gaussian_share(x as f64 + 0.5, d(rect.x), d(rect.max_x()), sigma)
        * gaussian_share(y as f64 + 0.5, d(rect.y), d(rect.max_y()), sigma)
}

fn largest_difference(frame: &Frame, size: usize, expected: impl Fn(usize, usize) -> f64) -> i32 {
    let mut largest = 0;
    for y in 0..size {
        for x in 0..size {
            let want = to_srgb_byte(expected(x, y));
            let got = frame.at(x, y);
            for value in &got[..3] {
                largest = largest.max((i32::from(*value) - want).abs());
            }
        }
    }
    largest
}

fn blurred_layer(bounds: Rect, blur: f32, children: Vec<Command>) -> Command {
    Command::Layer(Box::new(Layer {
        bounds,
        opacity: 1.0,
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

/// Draws `commands` into a square window of `size` pixels at `scale`, over white.
fn render(
    context: &elg_render::gpu::GpuContext,
    size: usize,
    scale: f32,
    commands: Vec<Command>,
) -> Frame {
    let scene = elg_render::display::Scene {
        size: Size::new(size as f32 / scale, size as f32 / scale),
        scale,
        background: Color::WHITE,
        commands,
    };
    let target = Target::offscreen(context, size as u32, size as u32);
    Renderer::new().render(context, &scene, &target);
    let frame = Frame {
        pixels: target.read_pixels(context),
        width: size,
    };
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
    frame
}

const CASES: [(f32, f32); 9] = [
    (0.0, 1.0),
    (0.5, 1.0),
    (1.0, 1.0),
    (1.0, 2.0),
    (3.0, 1.0),
    (20.0, 1.0),
    (60.0, 1.0),
    (100.0, 2.0),
    (200.0, 2.0),
];

#[test]
fn a_blurred_layer_is_a_gaussian_of_half_its_radius_times_the_scale() {
    let Some(context) = context() else { return };
    for (radius, scale) in CASES {
        let sigma = f64::from(radius * scale) / 2.0;
        let margin = (4.0 * sigma).ceil() as f32 + 8.0;
        let side = 100.0_f32;
        let size = (side * scale + 2.0 * margin).ceil() as usize;
        let pixels_rect = Rect::new(margin, margin, side * scale, side * scale);
        let rect = Rect::new(pixels_rect.x / scale, pixels_rect.y / scale, side, side);
        let content = vec![rect_command(rect)];
        let frame = render(
            &context,
            size,
            scale,
            vec![blurred_layer(rect, radius, content)],
        );
        let difference = largest_difference(&frame, size, |x, y| {
            1.0 - blurred_cover(pixels_rect, sigma, x, y)
        });
        assert!(
            difference <= 4,
            "radius {radius}, scale {scale}: off by {difference}"
        );
    }
}

fn rect_command(rect: Rect) -> Command {
    common::rect(rect, CornerRadii::default(), Color::BLACK)
}

#[test]
fn an_analytic_box_shadow_is_the_same_gaussian() {
    let Some(context) = context() else { return };
    for (radius, scale) in CASES {
        let sigma = f64::from(radius * scale) / 2.0;
        let margin = (4.0 * sigma).ceil() as f32 + 8.0;
        let side = 100.0_f32;
        let size = (side * scale + 2.0 * margin).ceil() as usize;
        let pixels_rect = Rect::new(margin, margin, side * scale, side * scale);
        let rect = Rect::new(pixels_rect.x / scale, pixels_rect.y / scale, side, side);
        let shadow = Command::BoxShadow(elg_render::display::BoxShadowCommand {
            rect,
            radii: CornerRadii::default(),
            color: Color::BLACK,
            radius,
        });
        let frame = render(&context, size, scale, vec![shadow]);
        let difference = largest_difference(&frame, size, |x, y| {
            1.0 - blurred_cover(pixels_rect, sigma, x, y)
        });
        assert!(
            difference <= 4,
            "radius {radius}, scale {scale}: off by {difference}"
        );
    }
}

#[test]
fn a_layers_shadow_is_the_same_gaussian_under_its_content() {
    let Some(context) = context() else { return };
    for (radius, scale) in CASES {
        let sigma = f64::from(radius * scale) / 2.0;
        let margin = (4.0 * sigma).ceil() as f32 + 8.0;
        let side = 100.0_f32;
        let size = (side * scale + 2.0 * margin).ceil() as usize;
        let pixels_rect = Rect::new(margin, margin, side * scale, side * scale);
        let rect = Rect::new(pixels_rect.x / scale, pixels_rect.y / scale, side, side);
        let shadow = elg_paint::Shadow {
            color: Color::BLACK,
            radius,
            x: 0.0,
            y: 0.0,
            spread: 0.0,
        };
        let command = Command::Layer(Box::new(Layer {
            bounds: rect,
            opacity: 1.0,
            shadow: Some(shadow),
            inner_shadow: None,
            blur: 0.0,
            blur_opaque: false,
            color_matrix: None,
            blend: elg_paint::BlendMode::Normal,
            transform: None,
            mask: None,
            children: vec![rect_command(rect)],
        }));
        let frame = render(&context, size, scale, vec![command]);
        // The content, over the shadow: what the content leaves of it shows.
        let difference = largest_difference(&frame, size, |x, y| {
            (1.0 - blurred_cover(pixels_rect, 0.0, x, y))
                * (1.0 - blurred_cover(pixels_rect, sigma, x, y))
        });
        assert!(
            difference <= 4,
            "radius {radius}, scale {scale}: off by {difference}"
        );
    }
}

#[test]
fn a_backdrop_blur_is_the_same_gaussian_of_what_is_behind_it() {
    let Some(context) = context() else { return };
    for (radius, scale) in CASES {
        let sigma = f64::from(radius * scale) / 2.0;
        let margin = (4.0 * sigma).ceil() as f32 + 8.0;
        let side = 100.0_f32;
        let size = (side * scale + 2.0 * margin).ceil() as usize;
        let pixels_rect = Rect::new(margin, margin, side * scale, side * scale);
        let rect = Rect::new(pixels_rect.x / scale, pixels_rect.y / scale, side, side);
        let window = size as f32 / scale;
        let glass = common::rect(
            Rect::new(0.0, 0.0, window, window),
            CornerRadii::default(),
            elg_paint::ShapeStyle::Backdrop(elg_paint::BackdropFill {
                blur: radius,
                ..Default::default()
            }),
        );
        let frame = render(&context, size, scale, vec![rect_command(rect), glass]);
        let difference = largest_difference(&frame, size, |x, y| {
            1.0 - blurred_cover(pixels_rect, sigma, x, y)
        });
        assert!(
            difference <= 4,
            "radius {radius}, scale {scale}: off by {difference}"
        );
    }
}
