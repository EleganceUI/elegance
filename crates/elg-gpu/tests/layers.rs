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

fn blurred_and_shadowed(children: Vec<Command>) -> Command {
    Command::Layer(Box::new(elg_display::Layer {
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
    let Some(context) = context_with(elg_gpu::EffectsSetting::Fewer) else {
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
    let Some(full) = context_with(elg_gpu::EffectsSetting::Full) else {
        return;
    };
    let frame = draw(
        &full,
        &scene(24, 24, Color::BLACK, vec![blurred_and_shadowed(content)]),
    );
    assert!(frame.at(6, 12)[0] > 0, "{:?}", frame.at(6, 12));
}

#[test]
fn with_fewer_effects_a_backdrop_blur_is_a_flat_fill() {
    let Some(context) = context_with(elg_gpu::EffectsSetting::Fewer) else {
        return;
    };
    let glass = rect(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        CornerRadii::default(),
        elg_paint::ShapeStyle::Backdrop(elg_paint::BackdropFill::default()),
    );
    let frame = draw(&context, &scene(8, 8, Color::WHITE, vec![glass]));
    // 85% of the window colour over the window colour is still white.
    assert_eq!(frame.at(4, 4)[0], 255);
    let behind = rect(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        CornerRadii::default(),
        Color::BLACK,
    );
    let glass = rect(
        Rect::new(0.0, 0.0, 8.0, 8.0),
        CornerRadii::default(),
        elg_paint::ShapeStyle::Backdrop(elg_paint::BackdropFill::default()),
    );
    let frame = draw(&context, &scene(8, 8, Color::WHITE, vec![behind, glass]));
    // It does not read what is behind it: 85% white over black, about 0.85 linear.
    assert!(frame.at(4, 4)[0] > 220, "{:?}", frame.at(4, 4));
}

#[test]
fn a_path_inside_a_layer_that_does_not_start_at_the_window_corner_lands_in_the_right_place() {
    let Some(context) = context() else { return };
    let square = path(
        &[&[(0.0, 0.0), (6.0, 0.0), (6.0, 6.0), (0.0, 6.0)]],
        Rect::new(0.0, 0.0, 6.0, 6.0),
        elg_geometry::Point::new(14.0, 14.0),
        Color::WHITE,
        elg_geometry::FillRule::NonZero,
    );
    // The layer's image starts at (10, 10), not at the window's corner.
    let grouped = layer(Rect::new(10.0, 10.0, 16.0, 16.0), 1.0, vec![square]);
    let frame = draw(&context, &scene(32, 32, Color::BLACK, vec![grouped]));
    assert_eq!(
        frame.at(16, 16)[0],
        255,
        "the square is where the path put it"
    );
    assert_eq!(frame.at(11, 11)[0], 0, "and not at the layer's corner");
    assert_eq!(frame.at(24, 24)[0], 0);
}

fn masked(bounds: Rect, content: Vec<Command>, mask: Vec<Command>) -> Command {
    Command::Layer(Box::new(elg_display::Layer {
        bounds,
        opacity: 1.0,
        shadow: None,
        inner_shadow: None,
        blur: 0.0,
        blur_opaque: false,
        color_matrix: None,
        blend: elg_paint::BlendMode::Normal,
        transform: None,
        mask: Some(mask),
        children: content,
    }))
}

#[test]
fn a_mask_keeps_only_where_its_alpha_is() {
    let Some(context) = context() else { return };
    let all = Rect::new(0.0, 0.0, 16.0, 16.0);
    let content = vec![rect(all, CornerRadii::default(), Color::WHITE)];
    // The mask: opaque on the left half, half-transparent on a strip, absent on the right.
    let mask = vec![
        rect(
            Rect::new(0.0, 0.0, 8.0, 16.0),
            CornerRadii::default(),
            Color::BLACK,
        ),
        rect(
            Rect::new(8.0, 0.0, 4.0, 16.0),
            CornerRadii::default(),
            Color::BLACK.with_alpha(0.5),
        ),
    ];
    let frame = draw(
        &context,
        &scene(16, 16, Color::BLACK, vec![masked(all, content, mask)]),
    );
    assert_eq!(
        frame.at(4, 8)[0],
        255,
        "where the mask is opaque, the content shows"
    );
    assert!(
        near(frame.at(10, 8)[0], 188, 3),
        "half-way through: {:?}",
        frame.at(10, 8)
    );
    assert_eq!(
        frame.at(14, 8)[0],
        0,
        "where there is no mask, nothing shows"
    );
}

#[test]
fn a_mask_can_be_a_filled_path() {
    let Some(context) = context() else { return };
    let all = Rect::new(0.0, 0.0, 24.0, 24.0);
    let content = vec![rect(all, CornerRadii::default(), Color::WHITE)];
    let diamond = path(
        &[&[(12.0, 2.0), (22.0, 12.0), (12.0, 22.0), (2.0, 12.0)]],
        all,
        elg_geometry::Point::default(),
        Color::BLACK,
        elg_geometry::FillRule::NonZero,
    );
    let frame = draw(
        &context,
        &scene(
            24,
            24,
            Color::BLACK,
            vec![masked(all, content, vec![diamond])],
        ),
    );
    assert_eq!(frame.at(12, 12)[0], 255);
    assert_eq!(frame.at(2, 2)[0], 0, "the corner is outside the diamond");
    assert_eq!(frame.at(21, 21)[0], 0);
}

fn with_inner_shadow(content: Vec<Command>, shadow: elg_paint::Shadow) -> Command {
    Command::Layer(Box::new(elg_display::Layer {
        bounds: Rect::new(0.0, 0.0, 40.0, 40.0),
        opacity: 1.0,
        shadow: None,
        inner_shadow: Some(shadow),
        blur: 0.0,
        blur_opaque: false,
        color_matrix: None,
        blend: elg_paint::BlendMode::Normal,
        transform: None,
        mask: None,
        children: content,
    }))
}

#[test]
fn a_layers_inner_shadow_darkens_inside_its_edges_and_leaves_the_middle() {
    let Some(context) = context() else { return };
    let content = vec![rect(
        Rect::new(8.0, 8.0, 24.0, 24.0),
        CornerRadii::default(),
        Color::WHITE,
    )];
    let shadow = elg_paint::Shadow {
        color: Color::BLACK,
        radius: 8.0,
        x: 0.0,
        y: 0.0,
        spread: 0.0,
    };
    let frame = draw(
        &context,
        &scene(
            40,
            40,
            Color::BLACK,
            vec![with_inner_shadow(content, shadow)],
        ),
    );
    let (edge, middle) = (frame.at(9, 20)[0], frame.at(20, 20)[0]);
    assert!(
        edge < middle,
        "darker near the edge: {edge} against {middle}"
    );
    assert!(middle > 240, "{middle}");
    assert_eq!(
        frame.at(2, 20)[0],
        0,
        "outside the content nothing is drawn"
    );
}

#[test]
fn an_inner_shadow_moved_down_shows_more_at_the_top_edge() {
    let Some(context) = context() else { return };
    let content = vec![rect(
        Rect::new(8.0, 8.0, 24.0, 24.0),
        CornerRadii::default(),
        Color::WHITE,
    )];
    let shadow = elg_paint::Shadow {
        color: Color::BLACK,
        radius: 6.0,
        x: 0.0,
        y: 4.0,
        spread: 0.0,
    };
    let frame = draw(
        &context,
        &scene(
            40,
            40,
            Color::BLACK,
            vec![with_inner_shadow(content, shadow)],
        ),
    );
    assert!(
        frame.at(20, 10)[0] < frame.at(20, 30)[0],
        "{} against {}",
        frame.at(20, 10)[0],
        frame.at(20, 30)[0]
    );
}
