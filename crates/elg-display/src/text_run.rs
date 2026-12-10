//! Building a glyph run from a text layout.

use crate::GlyphRun;
use crate::PlacedGlyph;
use elg_geometry::{Point, Rect};
use elg_paint::Color;
use elg_text::{FieldKind, FontId, FontLibrary, TextAlignment, TextLayout};

impl GlyphRun {
    /// Places the glyphs of `layout` in a frame whose top-left corner is `origin` and which is
    /// `frame_width` wide, one baseline per line snapped to device pixels at `scale`.
    ///
    /// There is a run for each font the plain glyphs are from, in the order the fonts first appear,
    /// and after them the runs of colour glyphs: each layer of one is a run in the colour of the
    /// layer, or in `color` where the font says the colour of the text, with the opacity of `color`
    /// over it. Layers go bottom first, and are drawn from distance fields of one channel.
    ///
    /// The bounds of a run are the union of the outline boxes of its glyphs, so they hold all the
    /// ink however far a glyph overhangs its advance. Glyphs without an outline (spaces) are left
    /// out, and so there is no run for text of only those.
    #[allow(clippy::too_many_arguments)]
    pub fn from_layout(
        fonts: &FontLibrary,
        layout: &TextLayout,
        kind: FieldKind,
        size: f32,
        color: Color,
        origin: Point,
        frame_width: f32,
        alignment: TextAlignment,
        scale: f32,
    ) -> Vec<Self> {
        let size = if size.is_finite() { size.max(0.0) } else { 0.0 };
        let mut plain: Vec<Self> = Vec::new();
        let mut layered: Vec<Self> = Vec::new();

        for (index, line) in layout.lines().iter().enumerate() {
            let left = origin.x + layout.line_offset(index, frame_width, alignment);
            let baseline = layout.baseline(index, origin.y, scale);

            for glyph in line.glyphs.iter().chain(&line.ellipsis) {
                let at = Point::new(left + glyph.x + glyph.x_offset, baseline - glyph.y_offset);

                if let Some(layers) = fonts.colour_layers(glyph.font, glyph.glyph) {
                    for layer in layers {
                        let layer_color = layer.color.map_or(color, |[r, g, b, a]| {
                            let channel = |value: u8| f32::from(value) / 255.0;

                            Color::new(channel(r), channel(g), channel(b), channel(a))
                                .with_alpha(channel(a) * color.a)
                        });

                        // A layer goes on the run before it when it is the same, and after it
                        // otherwise: layers of one colour that are not next to each other are not
                        // the same run, since what is between them is drawn over the first.
                        let same = |run: &Self| {
                            run.font == glyph.font
                                && run.color == layer_color
                                && run.kind == FieldKind::Single
                        };

                        add(
                            &mut layered,
                            fonts,
                            (glyph.font, layer.glyph),
                            (FieldKind::Single, size, layer_color),
                            at,
                            |runs| runs.last().is_some_and(same).then(|| runs.len() - 1),
                        );
                    }

                    continue;
                }

                add(
                    &mut plain,
                    fonts,
                    (glyph.font, glyph.glyph),
                    (kind, size, color),
                    at,
                    |runs| runs.iter().position(|run| run.font == glyph.font),
                );
            }
        }

        plain.extend(layered);

        plain
    }
}

/// Puts the glyph at `at` on the run that `find` picks, or on a new one: nothing for a glyph with no
/// outline.
fn add(
    runs: &mut Vec<GlyphRun>,
    fonts: &FontLibrary,
    (font, glyph): (FontId, u32),
    (kind, size, color): (FieldKind, f32, Color),
    at: Point,
    find: impl FnOnce(&[GlyphRun]) -> Option<usize>,
) {
    let Some((ink_x, ink_y, ink_width, ink_height)) = fonts.ink_bounds(font, glyph, size) else {
        return;
    };

    let ink = Rect::new(at.x + ink_x, at.y + ink_y, ink_width, ink_height);
    let index = match find(runs) {
        Some(index) => index,
        None => {
            runs.push(GlyphRun {
                font,
                kind,
                size,
                color,
                glyphs: Vec::new(),
                bounds: ink,
            });

            runs.len() - 1
        }
    };
    let run = &mut runs[index];

    run.glyphs.push(PlacedGlyph {
        glyph,
        x: at.x,
        y: at.y,
    });
    run.bounds = run.bounds.union(ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_text::{FontDescription, LayoutOptions, Weight};

    const FONT: &[u8] = include_bytes!("../../elg-text/tests/data/NotoSans-Regular-golden.ttf");

    fn setup() -> (FontLibrary, FontId) {
        let mut library = FontLibrary::new();

        let description = FontDescription {
            family: "Noto Sans".into(),
            weight: Weight::REGULAR,
            italic: false,
        };

        let id = library.register(FONT, 0, description).unwrap();

        (library, id)
    }

    /// The one run of `text` in the font, empty when there is nothing to draw.
    fn run(text: &str, size: f32, origin: Point) -> (GlyphRun, TextLayout) {
        let (library, font) = setup();
        let layout = library
            .layout(text, &LayoutOptions::new(font, size))
            .unwrap();

        let mut runs = GlyphRun::from_layout(
            &library,
            &layout,
            FieldKind::Multi,
            size,
            Color::WHITE,
            origin,
            layout.width(),
            TextAlignment::Leading,
            1.0,
        );

        assert!(runs.len() <= 1, "one font, one run");

        let run = runs.pop().unwrap_or(GlyphRun {
            font,
            kind: FieldKind::Multi,
            size,
            color: Color::WHITE,
            glyphs: Vec::new(),
            bounds: Rect::default(),
        });

        (run, layout)
    }

    #[test]
    fn spaces_are_left_out_and_every_other_glyph_is_placed_along_the_baseline() {
        let (run, layout) = run("a b", 20.0, Point::new(10.0, 5.0));

        assert_eq!(run.glyphs.len(), 2, "the space has no outline");

        let baseline = layout.baseline(0, 5.0, 1.0);

        assert!(run.glyphs.iter().all(|glyph| glyph.y == baseline));
        assert_eq!(run.glyphs[0].x, 10.0);
        assert!(run.glyphs[1].x > run.glyphs[0].x);
    }

    #[test]
    fn the_bounds_hold_the_ink_even_where_a_glyph_overhangs_its_advance() {
        let size = 96.0;
        let origin = Point::new(20.0, 10.0);

        let (run, layout) = run("jA", size, origin);

        // A j hangs left of its pen position, so the run starts left of the frame's edge.
        assert!(run.bounds.min_x() < origin.x, "{:?}", run.bounds);

        // And the bounds are the union of the glyphs' own boxes: they reach the ink's extremes.
        let (library, font) = setup();

        for glyph in &run.glyphs {
            let (x, y, width, height) = library.ink_bounds(font, glyph.glyph, size).unwrap();
            let ink = Rect::new(glyph.x + x, glyph.y + y, width, height);

            assert_eq!(run.bounds.union(ink), run.bounds);
        }

        assert!(layout.width() > 0.0);
    }

    #[test]
    fn lines_are_aligned_and_an_ellipsis_is_part_of_the_run() {
        let (library, font) = setup();

        let mut options = LayoutOptions::new(font, 20.0);
        options.max_width = Some(60.0);
        options.line_limit = Some(1);

        let layout = library.layout("one two three four five", &options).unwrap();

        let run = GlyphRun::from_layout(
            &library,
            &layout,
            FieldKind::Multi,
            20.0,
            Color::WHITE,
            Point::new(0.0, 0.0),
            100.0,
            TextAlignment::Trailing,
            1.0,
        )
        .remove(0);

        let right_edge = run.glyphs.iter().map(|g| g.x).fold(0.0, f32::max);

        assert!(
            right_edge > 100.0 - 40.0,
            "a trailing line sits against the right: {right_edge}"
        );

        let line = &layout.lines()[0];

        assert!(
            run.glyphs.len() >= line.glyphs.len(),
            "the ellipsis glyphs are placed too"
        );
    }

    #[test]
    fn empty_text_has_no_glyphs_and_empty_bounds() {
        let (run, _) = run("", 20.0, Point::new(3.0, 4.0));

        assert!(run.glyphs.is_empty());
        assert_eq!(run.bounds, Rect::default());
    }

    #[test]
    fn a_colour_glyph_is_a_run_for_each_layer_in_its_colour_over_the_plain_glyphs() {
        let mut library = FontLibrary::new();
        let description = |family: &str| FontDescription {
            family: family.into(),
            weight: Weight::REGULAR,
            italic: false,
        };
        let primary = library
            .register(
                &include_bytes!("../../elg-text/tests/data/Primary.ttf")[..],
                0,
                description("Primary"),
            )
            .unwrap();
        let colour = library
            .register(
                &include_bytes!("../../elg-text/tests/data/Colour.ttf")[..],
                0,
                description("Colour"),
            )
            .unwrap();

        library.add_emoji_font(colour);

        let text = "a\u{1F600}\u{2764}\u{FE0F}";
        let layout = library
            .layout(text, &LayoutOptions::new(primary, 20.0))
            .unwrap();
        let text_colour = Color::new(0.2, 0.4, 0.6, 0.5);
        let runs = GlyphRun::from_layout(
            &library,
            &layout,
            FieldKind::Multi,
            20.0,
            text_colour,
            Point::new(0.0, 0.0),
            layout.width(),
            TextAlignment::Leading,
            1.0,
        );

        // The plain letter first, in the text colour; then the face's two layers and the heart's two.
        assert_eq!(runs.len(), 5);
        assert_eq!((runs[0].font, runs[0].kind), (primary, FieldKind::Multi));
        assert_eq!(runs[0].color, text_colour);

        for run in &runs[1..] {
            assert_eq!((run.font, run.kind), (colour, FieldKind::Single));
            assert_eq!(run.glyphs.len(), 1);
        }

        // The layer colours are their own; the opacity of the text is on them.
        assert_eq!(runs[1].color, Color::new(1.0, 200.0 / 255.0, 0.0, 0.5));
        assert_eq!(runs[2].color, Color::new(0.0, 0.0, 0.0, 0.5));
        assert_eq!(runs[3].color, Color::new(1.0, 0.0, 0.0, 0.5));

        // A layer in the colour of the text takes it.
        assert_eq!(runs[4].color, text_colour);

        // Layers of one glyph are where the glyph is.
        assert_eq!(runs[1].glyphs[0].x, runs[2].glyphs[0].x);
        assert!(runs[3].glyphs[0].x > runs[1].glyphs[0].x);
    }
}
