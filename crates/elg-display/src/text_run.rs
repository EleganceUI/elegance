//! Building a glyph run from a text layout.

use crate::GlyphRun;
use crate::PlacedGlyph;
use elg_geometry::{Point, Rect};
use elg_paint::Color;
use elg_text::{FieldKind, FontLibrary, TextAlignment, TextLayout};

impl GlyphRun {
    /// Places the glyphs of `layout` in a frame whose top-left corner is `origin` and which is
    /// `frame_width` wide, one baseline per line snapped to device pixels at `scale`. There is a run
    /// for each font the glyphs are from, in the order the fonts first appear.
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
        let mut runs: Vec<Self> = Vec::new();

        for (index, line) in layout.lines().iter().enumerate() {
            let left = origin.x + layout.line_offset(index, frame_width, alignment);
            let baseline = layout.baseline(index, origin.y, scale);

            for glyph in line.glyphs.iter().chain(&line.ellipsis) {
                let Some((ink_x, ink_y, ink_width, ink_height)) =
                    fonts.ink_bounds(glyph.font, glyph.glyph, size)
                else {
                    continue;
                };

                let x = left + glyph.x + glyph.x_offset;
                let y = baseline - glyph.y_offset;
                let ink = Rect::new(x + ink_x, y + ink_y, ink_width, ink_height);
                let at = match runs.iter().position(|run| run.font == glyph.font) {
                    Some(at) => at,
                    None => {
                        runs.push(Self {
                            font: glyph.font,
                            kind,
                            size,
                            color,
                            glyphs: Vec::new(),
                            bounds: ink,
                        });

                        runs.len() - 1
                    }
                };
                let run = &mut runs[at];

                run.glyphs.push(PlacedGlyph {
                    glyph: glyph.glyph,
                    x,
                    y,
                });
                run.bounds = run.bounds.union(ink);
            }
        }

        runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_text::{FontDescription, FontId, LayoutOptions, Weight};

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
}
