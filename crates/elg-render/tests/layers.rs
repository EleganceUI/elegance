//! Layers: content drawn into its own image, then composited.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::Color;
use elg_render::display::{Clip, Command};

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
    Command::Layer(Box::new(elg_render::display::Layer {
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

#[test]
fn a_rotated_layer_edges_are_anti_aliased() {
    let Some(context) = context() else { return };
    // A tight opaque white square rotated 15 degrees with no blur or shadow must still have smooth
    // anti-aliased pixels along its rotated outer edges (not hard 0/255 staircases).
    let bounds = Rect::new(20.0, 20.0, 40.0, 40.0);
    let square = rect(bounds, CornerRadii::default(), Color::WHITE);
    let turn = elg_paint::LayerTransform::rotate_scale(
        15.0,
        1.0,
        1.0,
        elg_geometry::Point::new(40.0, 40.0),
    );
    let rotated = effect_layer(bounds, None, Some(turn), vec![square]);
    let frame = draw(&context, &scene(80, 80, Color::BLACK, vec![rotated]));

    let mut blended = 0usize;
    for y in 10..70 {
        for x in 10..70 {
            let v = frame.at(x, y)[0];
            if v > 10 && v < 245 {
                blended += 1;
            }
        }
    }
    assert!(
        blended >= 40,
        "rotated layer edges should be smoothly anti-aliased, found only {blended} blended pixels"
    );
}

fn blurred_and_shadowed(children: Vec<Command>) -> Command {
    Command::Layer(Box::new(elg_render::display::Layer {
        bounds: Rect::new(8.0, 8.0, 8.0, 8.0),
        opacity: 1.0,
        shadow: Some(elg_paint::Shadow {
            color: Color::WHITE,
            radius: 8.0,
            x: 0.0,
            y: 0.0,
            spread: 0.0,
        }),
        inner_shadow: None,
        blur: 6.0,
        blur_opaque: false,
        color_matrix: None,
        blend: elg_paint::BlendMode::Normal,
        transform: None,
        mask: None,
        children,
    }))
}

#[test]
fn with_fewer_effects_a_blurred_layer_is_drawn_sharp_and_without_its_shadow() {
    let Some(context) = context_with(elg_render::gpu::EffectsSetting::Fewer) else {
        return;
    };
    let content = vec![rect(
        Rect::new(8.0, 8.0, 8.0, 8.0),
        CornerRadii::default(),
        Color::WHITE,
    )];
    let frame = draw(
        &context,
        &scene(
            24,
            24,
            Color::BLACK,
            vec![blurred_and_shadowed(content.clone())],
        ),
    );
    assert_eq!(frame.at(12, 12)[0], 255);
    assert_eq!(frame.at(7, 12)[0], 0, "no blur reaches outside the square");
    assert_eq!(frame.at(4, 12)[0], 0, "and no shadow either");
    // With full effects the same layer does spread beyond its square.
    let Some(full) = context_with(elg_render::gpu::EffectsSetting::Full) else {
        return;
    };
    let frame = draw(
        &full,
        &scene(24, 24, Color::BLACK, vec![blurred_and_shadowed(content)]),
    );
    assert!(frame.at(6, 12)[0] > 0, "{:?}", frame.at(6, 12));
}

#[test]
fn with_fewer_effects_a_backdrop_is_the_tint_with_brightness_added_at_85_percent() {
    let Some(context) = context_with(elg_render::gpu::EffectsSetting::Fewer) else {
        return;
    };
    let glass = |tint: Color, brightness: f32, saturation: f32, noise: f32| {
        rect(
            Rect::new(0.0, 0.0, 8.0, 8.0),
            CornerRadii::default(),
            elg_paint::ShapeStyle::Backdrop(elg_paint::BackdropFill {
                blur: 20.0,
                saturation,
                brightness,
                noise,
                tint,
            }),
        )
    };
    let behind = rect(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        CornerRadii::default(),
        Color::rgb(0.0, 1.0, 0.0),
    );
    // A mid-gray tint over a green window at 0.85: it does not read the green, and brightness lifts it.
    let plain = draw(
        &context,
        &scene(
            8,
            8,
            Color::BLACK,
            vec![
                behind.clone(),
                glass(Color::rgb(0.5, 0.5, 0.5), 0.0, 1.0, 0.0),
            ],
        ),
    );
    let lifted = draw(
        &context,
        &scene(
            8,
            8,
            Color::BLACK,
            vec![
                behind.clone(),
                glass(Color::rgb(0.5, 0.5, 0.5), 0.2, 1.0, 0.0),
            ],
        ),
    );
    let ignored = draw(
        &context,
        &scene(
            8,
            8,
            Color::BLACK,
            vec![behind, glass(Color::rgb(0.5, 0.5, 0.5), 0.0, 0.0, 0.5)],
        ),
    );
    let p = plain.at(4, 4);
    assert!(
        p[0] > 60 && p[0] < 140,
        "mostly the gray tint, not the green behind: {p:?}"
    );
    assert!(
        lifted.at(4, 4)[0] > p[0] + 20,
        "brightness is added: {:?} against {p:?}",
        lifted.at(4, 4)
    );
    assert_eq!(ignored.at(4, 4), p, "saturation and noise are ignored");
}

#[test]
fn an_offset_layer_drop_shadow_does_not_clip_opposite_its_offset() {
    let Some(context) = context() else { return };
    // A 20x20 red square at (10, 20), with a wide white drop shadow shifted +24px right (so the
    // shadow center is at x = 44, left edge of unblurred shadow at x = 34, well clear of the square
    // at x = 10..30). The blur tail to the LEFT of x = 34 (e.g. at x = 31) must be visible and not
    // hard-clipped at the layer's own left edge.
    let square = rect(
        Rect::new(10.0, 20.0, 20.0, 20.0),
        CornerRadii::default(),
        Color::rgb(1.0, 0.0, 0.0),
    );
    let shadowed = Command::Layer(Box::new(elg_render::display::Layer {
        bounds: Rect::new(10.0, 20.0, 20.0, 20.0),
        opacity: 1.0,
        shadow: Some(elg_paint::Shadow {
            color: Color::WHITE,
            radius: 10.0,
            x: 24.0,
            y: 0.0,
            spread: 0.0,
        }),
        inner_shadow: None,
        blur: 0.0,
        blur_opaque: false,
        color_matrix: None,
        blend: elg_paint::BlendMode::Normal,
        transform: None,
        mask: None,
        children: vec![square],
    }));
    let frame = draw(&context, &scene(80, 60, Color::BLACK, vec![shadowed]));
    let left_tail = frame.at(32, 30);
    assert!(
        left_tail[0] > 40 && left_tail[1] > 40 && left_tail[2] > 40,
        "blur tail opposite shadow offset must not be hard-clipped: {left_tail:?}"
    );
}

#[test]
fn a_transformed_layer_drop_shadow_follows_the_layer_transform_and_counts_spread() {
    let Some(context) = context() else { return };
    // A wide bar turned 90 degrees about its center (20, 20) becomes vertical at x=18..22, y=8..32.
    // Its shadow shifted +16px right must also be vertical at x=34..38, y=8..32 (NOT horizontal!).
    let bar = rect(
        Rect::new(8.0, 18.0, 24.0, 4.0),
        CornerRadii::default(),
        Color::rgb(1.0, 0.0, 0.0),
    );
    let turn = elg_paint::LayerTransform::rotate_scale(
        90.0,
        1.0,
        1.0,
        elg_geometry::Point::new(20.0, 20.0),
    );
    let shadowed = Command::Layer(Box::new(elg_render::display::Layer {
        bounds: Rect::new(8.0, 18.0, 24.0, 4.0),
        opacity: 1.0,
        shadow: Some(elg_paint::Shadow {
            color: Color::WHITE,
            radius: 2.0,
            x: 16.0,
            y: 0.0,
            spread: 0.0,
        }),
        inner_shadow: None,
        blur: 0.0,
        blur_opaque: false,
        color_matrix: None,
        blend: elg_paint::BlendMode::Normal,
        transform: Some(turn),
        mask: None,
        children: vec![bar.clone()],
    }));
    let frame = draw(&context, &scene(60, 40, Color::BLACK, vec![shadowed]));
    let rotated_shadow_top = frame.at(36, 10);
    let unrotated_shadow_right = frame.at(46, 20);
    assert!(
        rotated_shadow_top[0] > 120 && rotated_shadow_top[1] > 120,
        "shadow must be rotated with the layer: {rotated_shadow_top:?}"
    );
    assert!(
        unrotated_shadow_right[0] < 10,
        "shadow must not remain unrotated: {unrotated_shadow_right:?}"
    );

    // Non-zero spread on a layer shadow is counted as unsupported rather than silently dropped.
    let spread_layer = Command::Layer(Box::new(elg_render::display::Layer {
        bounds: Rect::new(8.0, 18.0, 24.0, 4.0),
        opacity: 1.0,
        shadow: Some(elg_paint::Shadow {
            color: Color::WHITE,
            radius: 4.0,
            x: 0.0,
            y: 0.0,
            spread: 3.0,
        }),
        inner_shadow: None,
        blur: 0.0,
        blur_opaque: false,
        color_matrix: None,
        blend: elg_paint::BlendMode::Normal,
        transform: None,
        mask: None,
        children: vec![bar],
    }));
    let mut renderer = elg_render::gpu::Renderer::new();
    let target = elg_render::gpu::Target::offscreen(&context, 60, 40);
    let report = renderer.render(
        &context,
        &scene(60, 40, Color::BLACK, vec![spread_layer]),
        &target,
    );
    assert_eq!(report.unsupported, 1);
}

#[test]
fn dragging_a_blur_radius_over_gradients_and_backdrops_renders_cleanly_across_many_frames() {
    let Some(context) = context() else { return };
    let mut frames = elg_render::gpu::FrameRenderer::new();
    let gradient = elg_paint::ShapeStyle::Linear(elg_paint::LinearGradient::colors([
        Color::rgb(1.0, 0.2, 0.2),
        Color::rgb(0.2, 0.4, 1.0),
    ]));

    for step in 0..40_u32 {
        let radius = 1.0 + step as f32 * 0.6;
        let blurred = Command::Layer(Box::new(elg_render::display::Layer {
            bounds: Rect::new(20.0, 20.0, 120.0, 50.0),
            opacity: 1.0,
            shadow: None,
            inner_shadow: None,
            blur: radius,
            blur_opaque: false,
            color_matrix: None,
            blend: elg_paint::BlendMode::Normal,
            transform: None,
            mask: None,
            children: vec![rect(
                Rect::new(20.0, 20.0, 120.0, 50.0),
                CornerRadii::default(),
                gradient.clone(),
            )],
        }));
        let glass = rect(
            Rect::new(30.0, 85.0, 100.0, 24.0),
            CornerRadii::default(),
            elg_paint::ShapeStyle::Backdrop(elg_paint::BackdropFill {
                blur: 10.0,
                saturation: 1.4,
                ..Default::default()
            }),
        );
        let backdrop = rect(
            Rect::new(20.0, 80.0, 120.0, 34.0),
            CornerRadii::default(),
            gradient.clone(),
        );
        let frame_scene = scene(160, 130, Color::BLACK, vec![blurred, backdrop, glass]);
        frames.render(&context, &frame_scene);
    }

    let image = frames.image().expect("rendered frame");
    let pixels = image.read_pixels(&context);
    let center = (45 * image.width as usize + 80) * 4;
    assert!(
        pixels[center] > 30 || pixels[center + 2] > 30,
        "blurred gradient center should remain visible: {:?}",
        &pixels[center..center + 4]
    );
    assert_eq!(context.errors().count(), 0);
}
