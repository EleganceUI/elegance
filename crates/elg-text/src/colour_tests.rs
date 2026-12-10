//! Colour glyphs of COLR version 1, on a font that has one glyph for each kind of paint.

use crate::*;

const COLOUR1: &[u8] = include_bytes!("../tests/data/Colour1.ttf");

fn library() -> (FontLibrary, FontId) {
    let mut library = FontLibrary::new();
    let description = FontDescription {
        family: "Colour1".into(),
        weight: Weight::REGULAR,
        italic: false,
    };
    let font = library.register(COLOUR1, 0, description).unwrap();

    (library, font)
}

/// The glyph that the font has for the emoji `U+1F601 + n`, as text is shaped to it.
fn glyph_of(library: &FontLibrary, font: FontId, n: u32) -> u32 {
    let text = char::from_u32(0x1F601 + n).unwrap().to_string();

    library.shape(font, &text, 10.0).unwrap().glyphs[0].glyph
}

fn fills(n: u32) -> Vec<ColourFill> {
    let (library, font) = library();
    let glyph = glyph_of(&library, font, n);

    library.colour_glyph(font, glyph).unwrap().fills.clone()
}

#[test]
fn a_colour_of_the_palette_keeps_its_colour_and_takes_the_opacity_of_the_paint() {
    let [ColourFill::Layer { color, .. }] = fills(0)[..] else {
        panic!("not one layer: {:?}", fills(0));
    };

    assert_eq!(color.rgb, Some([255, 200, 0]));
    assert!((color.alpha - 0.5).abs() < 0.01, "{}", color.alpha);
}

#[test]
fn the_colour_of_the_text_stays_the_colour_of_the_text_with_the_opacity_of_the_paint() {
    // The font's paint is half opaque, which the reader of the table multiplies into the colour that
    // stands for the text: it must still be told from a colour that is not.
    let [ColourFill::Layer { color, .. }] = fills(1)[..] else {
        panic!("not one layer: {:?}", fills(1));
    };

    assert_eq!(color.rgb, None);
    assert!((color.alpha - 0.5).abs() < 0.01, "{}", color.alpha);
}

#[test]
fn a_fill_that_is_moved_is_a_path_in_ems_with_y_down() {
    let [ColourFill::Path { bounds, paint, .. }] = &fills(2)[..] else {
        panic!("not one path: {:?}", fills(2));
    };

    // The square of 300 units from x = 100 at 1000 units to the em, moved by 100 each way: its left
    // edge is at 0.2, its top at -(100 + 300) / 1000 = -0.4 with y up turned down.
    assert!((bounds.x - 0.2).abs() < 1e-3, "{bounds:?}");
    assert!((bounds.y + 0.4).abs() < 1e-3, "{bounds:?}");
    assert!((bounds.width - 0.3).abs() < 1e-3, "{bounds:?}");
    assert!((bounds.height - 0.3).abs() < 1e-3, "{bounds:?}");
    assert!(matches!(paint, ColourPaint::Solid(color) if color.rgb == Some([255, 0, 0])));
}

#[test]
fn a_linear_gradient_runs_along_the_normal_of_its_rotation_line() {
    let [ColourFill::Path { paint, .. }] = &fills(3)[..] else {
        panic!("not one path: {:?}", fills(3));
    };
    let ColourPaint::Linear { start, end, stops } = paint else {
        panic!("not linear: {paint:?}");
    };

    // From (100, 0) to (400, 0), turned by the line to (100, 300): it runs across, along the x
    // axis, as far as the second place reaches on it. Ems, y down.
    assert!(
        (start.0 - 0.1).abs() < 1e-3 && start.1.abs() < 1e-3,
        "{start:?}"
    );
    assert!((end.0 - 0.4).abs() < 1e-3 && end.1.abs() < 1e-3, "{end:?}");
    assert_eq!(stops.len(), 2);
    assert_eq!(stops[0].color.rgb, Some([255, 0, 0]));
    assert_eq!(stops[1].color.rgb, Some([0, 0, 255]));
}

#[test]
fn a_radial_gradient_is_rings_around_the_end_circle_in_ems() {
    let [ColourFill::Path { paint, .. }] = &fills(4)[..] else {
        panic!("not one path: {:?}", fills(4));
    };
    let ColourPaint::Radial {
        center,
        start_radius,
        end_radius,
        ..
    } = paint
    else {
        panic!("not radial: {paint:?}");
    };

    assert!(
        (center.0 - 0.25).abs() < 1e-3 && (center.1 + 0.15).abs() < 1e-3,
        "{center:?}"
    );
    assert_eq!(*start_radius, 0.0);
    assert!((end_radius - 0.2).abs() < 1e-3);
}

#[test]
fn a_sweep_gradient_is_the_mean_of_its_stops() {
    // Red and blue, and so a colour of one glyph, which is drawn as a layer.
    let [ColourFill::Layer { color, .. }] = &fills(5)[..] else {
        panic!("not one layer: {:?}", fills(5));
    };

    assert_eq!(color.rgb, Some([128, 0, 128]));
}

#[test]
fn a_list_of_layers_is_each_layer_in_order() {
    let fills = fills(6);

    assert_eq!(fills.len(), 2);

    let colours: Vec<_> = fills
        .iter()
        .map(|fill| match fill {
            ColourFill::Layer { color, .. } => color.rgb,
            other => panic!("not a layer: {other:?}"),
        })
        .collect();

    assert_eq!(colours, [Some([255, 200, 0]), Some([0, 0, 0])]);
}

#[test]
fn a_colour_glyph_is_read_once_and_kept() {
    let (library, font) = library();
    let glyph = glyph_of(&library, font, 4);
    let first = library.colour_glyph(font, glyph).unwrap();
    let again = library.colour_glyph(font, glyph).unwrap();

    assert!(std::sync::Arc::ptr_eq(&first, &again));
}

#[test]
fn a_stop_in_the_colour_of_the_text_is_told_from_the_colours_of_the_palette() {
    // The last glyph's gradient runs from yellow to the colour of the text, in full.
    let [ColourFill::Path { paint, .. }] = &fills(7)[..] else {
        panic!("not one path: {:?}", fills(7));
    };
    let ColourPaint::Linear { stops, .. } = paint else {
        panic!("not linear: {paint:?}");
    };

    assert_eq!(stops[0].color.rgb, Some([255, 200, 0]));
    assert_eq!(stops[1].color.rgb, None);
    assert_eq!(stops[1].color.alpha, 1.0);
}

#[test]
fn colour_glyphs_are_kept_by_their_bytes_and_the_one_used_longest_ago_is_let_go_first() {
    let (library, font) = library();
    let (a, b, c) = (
        glyph_of(&library, font, 3),
        glyph_of(&library, font, 4),
        glyph_of(&library, font, 2),
    );
    // A layer of one colour is the first used and takes the least.
    let layer = library
        .colour_glyph(font, glyph_of(&library, font, 0))
        .unwrap();
    let first = library.colour_glyph(font, a).unwrap();
    let second = library.colour_glyph(font, b).unwrap();

    // A gradient glyph takes more than a layer of one colour: its outline and its stops.
    assert!(first.bytes() > layer.bytes());

    // Room for two gradient glyphs and not the layer too: the layer, used first, goes. Then the
    // first is used again and a third needs room: the second is the one let go.
    library.set_colour_glyph_budget(first.bytes() + second.bytes());
    library.colour_glyph(font, a);
    library.colour_glyph(font, c);

    // The one that was not used again is the one that was let go: it is read again, as it was.
    let kept = library.colour_glyph(font, a).unwrap();
    let again = library.colour_glyph(font, b).unwrap();

    assert!(std::sync::Arc::ptr_eq(&first, &kept));
    assert!(!std::sync::Arc::ptr_eq(&second, &again));
    assert_eq!(*second, *again);
}
