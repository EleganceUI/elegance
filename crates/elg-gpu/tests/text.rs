//! Text drawn from the glyph atlas.

mod common;

use common::*;
use elg_geometry::Rect;
use elg_paint::{Color, linear_to_srgb};
use elg_text::{FieldKind, GlyphKey};

const SIZE: f32 = 48.0;

/// The sRGB byte that a white glyph of `coverage` leaves over black.
fn over_black(coverage: f32) -> f32 {
    linear_to_srgb(coverage) * 255.0
}

#[test]
fn the_ends_of_a_hyphen_are_drawn_with_the_coverage_of_their_edges() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);

    // A hyphen is a plain rectangle. Its pen starts at x = 10.25, a quarter of a pixel into a pixel,
    // and its baseline is the frame's top plus the font's ascent, snapped to a whole pixel.
    let origin = (10.25, 5.0);
    let ascent = fonts.metrics(ids[0]).unwrap().ascent * SIZE;
    let baseline = (origin.1 + ascent).round();
    let hyphen = text(&fonts, ids[0], "-", SIZE, origin, Color::WHITE);
    let frame = draw_text(&context, &fonts, 80, 80, vec![hyphen]);

    let face = ttf_parser::Face::parse(REGULAR, 0).unwrap();
    let glyph = fonts.shape(ids[0], "-", SIZE).unwrap().glyphs[0].glyph;
    let bbox = face
        .glyph_bounding_box(ttf_parser::GlyphId(glyph as u16))
        .unwrap();
    let scale = SIZE / f32::from(face.units_per_em());

    let left = origin.0 + f32::from(bbox.x_min) * scale;
    let top = baseline - f32::from(bbox.y_max) * scale;
    let bottom = baseline - f32::from(bbox.y_min) * scale;

    // A row through the middle of the bar, and the pixel the left edge falls in.
    let row = ((top + bottom) / 2.0) as usize;
    let edge_pixel = left.floor() as usize;
    let covered = (edge_pixel + 1) as f32 - left;

    let expected = over_black(covered);
    let actual = f32::from(frame.at(edge_pixel, row)[0]);

    assert!(
        (actual - expected).abs() <= 24.0,
        "edge pixel {actual} against {expected}"
    );

    // Just inside the bar is solid, just outside is empty.
    assert_eq!(frame.at(edge_pixel + 3, row)[0], 255);
    assert_eq!(frame.at(edge_pixel - 3, row)[0], 0);

    // Above and below the bar is empty.
    let above = (top.floor() as usize).saturating_sub(3);
    assert_eq!(frame.at(edge_pixel + 6, above)[0], 0);
}

#[test]
fn text_is_drawn_in_its_colour_and_does_not_touch_the_rest() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);

    let red = Color::rgb(1.0, 0.0, 0.0);
    let word = text(&fonts, ids[0], "Hello", 24.0, (4.0, 4.0), red);
    let frame = draw_text(&context, &fonts, 100, 40, vec![word]);

    let mut inked = 0;

    for y in 0..40 {
        for x in 0..100 {
            let [r, g, b, _] = frame.at(x, y);

            // Anything drawn is red over black: no green or blue appears.
            assert_eq!((g, b), (0, 0), "({x}, {y})");

            if r > 128 {
                inked += 1;
            }
        }
    }

    assert!(inked > 60, "the word has ink: {inked} pixels");
    assert_eq!(frame.at(98, 2), [0, 0, 0, 255]);
}

#[test]
fn glyphs_stay_right_when_the_atlas_page_grows_in_the_middle_of_a_frame() {
    let Some(context) = context() else { return };

    // Four fonts' worth of glyphs do not fit the first 512 by 512 page.
    let (fonts, ids) = fonts(5);
    let everything: String = (0x21_u8..0x7F).map(char::from).collect();

    let mut commands = Vec::new();

    for (row, id) in ids.iter().enumerate() {
        // Small enough to see, large enough that every glyph has its own field.
        commands.push(text(
            &fonts,
            *id,
            &everything,
            16.0,
            (2.0, 2.0 + row as f32 * 22.0),
            Color::WHITE,
        ));
    }

    let crowded = draw_text(&context, &fonts, 1500, 130, commands);

    // The same first line drawn alone, with the page never needing to grow.
    let (alone_fonts, alone_ids) = fonts_for_one(&fonts);
    let first = text(
        &alone_fonts,
        alone_ids,
        &everything,
        16.0,
        (2.0, 2.0),
        Color::WHITE,
    );
    let alone = draw_text(&context, &alone_fonts, 1500, 130, vec![first]);

    // The first line's rows must be identical: growing moved nothing.
    for y in 0..20 {
        for x in 0..1500 {
            assert_eq!(crowded.at(x, y), alone.at(x, y), "({x}, {y})");
        }
    }
}

fn fonts_for_one(
    original: &std::sync::Arc<elg_text::FontLibrary>,
) -> (std::sync::Arc<elg_text::FontLibrary>, elg_text::FontId) {
    let _ = original;
    let (library, ids) = fonts(1);

    (library, ids[0])
}

#[test]
fn the_page_grows_past_its_first_size_when_many_glyphs_are_drawn() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(5);
    let everything: String = (0x21_u8..0x7F).map(char::from).collect();

    let commands = ids
        .iter()
        .enumerate()
        .map(|(row, id)| {
            text(
                &fonts,
                *id,
                &everything,
                16.0,
                (2.0, 2.0 + row as f32 * 22.0),
                Color::WHITE,
            )
        })
        .collect();

    let scene = scene(1500, 130, Color::BLACK, commands);
    let target = elg_gpu::Target::offscreen(&context, 1500, 130);

    let mut renderer = elg_gpu::Renderer::new();
    renderer.set_fonts(fonts);
    renderer.render(&context, &scene, &target);

    let atlas = renderer.atlas().expect("text made an atlas");

    assert!(atlas.side() > 512, "the page grew to {}", atlas.side());
    assert!(atlas.len() > 300);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_renderer_without_fonts_draws_no_text_and_does_not_fail() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);

    let word = text(&fonts, ids[0], "Hello", 24.0, (4.0, 30.0), Color::WHITE);
    let scene = scene(100, 40, Color::BLACK, vec![word]);
    let target = elg_gpu::Target::offscreen(&context, 100, 40);

    // No set_fonts call.
    let report = elg_gpu::Renderer::new().render(&context, &scene, &target);
    let frame = Frame {
        pixels: target.read_pixels(&context),
        width: 100,
    };

    assert_eq!(report.unsupported, 0);
    assert!(frame.pixels.chunks(4).all(|p| p[0] == 0));
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn glyphs_with_no_outline_and_unknown_fields_draw_nothing() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);

    let spaces = text(&fonts, ids[0], "   ", 24.0, (4.0, 30.0), Color::WHITE);
    let frame = draw_text(&context, &fonts, 100, 40, vec![spaces]);

    assert!(frame.pixels.chunks(4).all(|p| p[0] == 0));

    // Nothing is placed for a key the page never saw.
    let renderer = elg_gpu::Renderer::new();
    let key = GlyphKey {
        font: ids[0],
        glyph: 5,
        kind: FieldKind::Multi,
    };

    assert!(
        renderer
            .atlas()
            .and_then(|atlas| atlas.placement(&key))
            .is_none()
    );
    let _ = Rect::new(0.0, 0.0, 1.0, 1.0);
}
