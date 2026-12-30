//! What a run of text asks for beyond its font: a colour of its own, a rounded background, and
//! lines under it and through it.

use crate::display::{Command, PathCommand, RectCommand};
use elg_geometry::{CornerRadii, FillRule, LineCap, Path, Point, Rect};
use elg_paint::{Color, ShapeStyle, TextDecoration, TextShadow, TextStroke};
use elg_text::{LaidGlyph, TextAlignment, TextLayout};
use std::sync::Arc;

/// How far a background reaches beyond the text on each side, in points.
const BACKGROUND_PAD: f32 = 2.0;
/// The radius of the corners of a background, in points.
const BACKGROUND_RADIUS: f32 = 3.0;
/// How far under the baseline an underline is, in points.
const UNDERLINE_OFFSET: f32 = 2.0;
/// How far above the baseline a line through the text is, as a fraction of the ascent.
const STRIKE_HEIGHT: f32 = 0.3;

/// What the glyphs of one run look like beyond the font.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunLook {
    /// The fill style of its glyphs and lines; none is the text's.
    pub fill: Option<ShapeStyle>,
    /// A rounded highlight behind it.
    pub background: Option<Color>,
    pub underline: Option<TextDecoration>,
    pub strikethrough: Option<TextDecoration>,
}

/// The fills and decorations of a text laid out in runs.
#[derive(Debug, Clone)]
pub struct TextLook<'a> {
    /// The fill of the text outside the runs, and of the runs that have none.
    pub fill: ShapeStyle,
    /// The look of the glyphs of run number `i + 1` is `runs[i]`; a number past the end is plain.
    pub runs: &'a [RunLook],
    /// A rounded highlight behind the text outside the runs, and behind the runs that have none.
    pub background: Option<Color>,
    /// Underlines the whole text, except for the runs that have a line of their own.
    pub underline: Option<TextDecoration>,
    /// Strikes through the whole text, except for the runs that have a line of their own.
    pub strikethrough: Option<TextDecoration>,
    /// Optional shadow drawn behind the glyphs.
    pub shadow: Option<TextShadow>,
    /// Optional outline drawn around the glyphs.
    pub stroke: Option<TextStroke>,
}

impl<'a> TextLook<'a> {
    /// Every glyph in `fill`, with no decoration.
    pub fn plain(fill: impl Into<ShapeStyle>) -> Self {
        Self {
            fill: fill.into(),
            runs: &[],
            background: None,
            underline: None,
            strikethrough: None,
            shadow: None,
            stroke: None,
        }
    }

    /// Plain text in `fill` with optional whole-text underline and strikethrough.
    pub fn decorated(
        fill: impl Into<ShapeStyle>,
        underline: Option<TextDecoration>,
        strikethrough: Option<TextDecoration>,
    ) -> Self {
        Self {
            fill: fill.into(),
            runs: &[],
            background: None,
            underline,
            strikethrough,
            shadow: None,
            stroke: None,
        }
    }

    /// Text in `fill` with per-run looks.
    pub fn with_runs(fill: impl Into<ShapeStyle>, runs: &'a [RunLook]) -> Self {
        Self {
            fill: fill.into(),
            runs,
            background: None,
            underline: None,
            strikethrough: None,
            shadow: None,
            stroke: None,
        }
    }

    /// Adds a highlight behind the text to this look.
    pub fn with_background(mut self, background: Option<Color>) -> Self {
        self.background = background;

        self
    }

    /// Adds a text shadow to this look.
    pub fn with_shadow(mut self, shadow: Option<TextShadow>) -> Self {
        self.shadow = shadow;

        self
    }

    /// Adds a text outline to this look.
    pub fn with_stroke(mut self, stroke: Option<TextStroke>) -> Self {
        self.stroke = stroke;

        self
    }

    /// The look of the run a glyph is in; outside every run the text's own.
    fn of(&self, run: u32) -> RunLook {
        let mut own = (run as usize)
            .checked_sub(1)
            .and_then(|index| self.runs.get(index))
            .cloned()
            .unwrap_or_default();

        own.background = own.background.or(self.background);
        own.underline = own.underline.or_else(|| self.underline.clone());
        own.strikethrough = own.strikethrough.or_else(|| self.strikethrough.clone());

        own
    }

    /// The fill style of the glyphs of a run.
    pub(crate) fn fill_of(&self, run: u32) -> ShapeStyle {
        self.of(run).fill.unwrap_or_else(|| self.fill.clone())
    }
}

/// Consecutive glyphs of one run on one line, which a decoration is drawn along.
struct Stretch {
    /// The look of the run.
    look: RunLook,
    /// The fill style the glyphs and lines are in.
    fill: ShapeStyle,
    left: f32,
    width: f32,
    /// The size of its glyphs, as a fraction of that of the text.
    scale: f32,
}

/// The stretches of a line that have a look of their own, from `left`, the line's offset. The
/// spaces that hang at the end of a line are not part of one.
fn stretches(glyphs: &[LaidGlyph], left: f32, look: &TextLook, text_size: f32) -> Vec<Stretch> {
    let visible = glyphs
        .iter()
        .rposition(|glyph| !glyph.is_space)
        .map_or(0, |last| last + 1);
    let mut found: Vec<Stretch> = Vec::new();
    let mut open: Option<u32> = None;

    for glyph in &glyphs[..visible] {
        let mut own = look.of(glyph.run);

        if glyph.placeholder {
            // What is there is not text, so no line goes under it or through it.
            own.underline = None;
            own.strikethrough = None;
        }

        let decorated =
            own.background.is_some() || own.underline.is_some() || own.strikethrough.is_some();

        if !decorated {
            open = None;

            continue;
        }

        let end = left + glyph.x + glyph.advance;

        match (open, found.last_mut()) {
            (Some(run), Some(stretch)) if run == glyph.run => {
                stretch.width = (end - stretch.left).max(stretch.width);
            }
            _ => {
                found.push(Stretch {
                    look: own,
                    fill: look.fill_of(glyph.run),
                    left: left + glyph.x,
                    width: glyph.advance.max(0.0),
                    scale: if text_size > 0.0 {
                        glyph.size / text_size
                    } else {
                        1.0
                    },
                });
                open = Some(glyph.run);
            }
        }
    }

    found
}

fn rectangle(rect: Rect, radius: f32, fill: ShapeStyle) -> Command {
    Command::Rect(RectCommand {
        rect,
        radii: CornerRadii::all(radius),
        fill,
        border: Color::CLEAR,
        border_width: 0.0,
    })
}

/// The pixel at `scale` pixels to a point that `value` is on.
fn snap(value: f32, scale: f32) -> f32 {
    if scale > 0.0 && scale.is_finite() {
        (value * scale).round() / scale
    } else {
        value
    }
}

/// The backgrounds of the runs that have one, in a frame whose top-left corner is `origin`: a
/// rounded rectangle along each stretch of a run on a line, a little wider than the text and a
/// little shorter than the line. They go under everything else that is drawn of the text.
pub fn run_backgrounds(
    layout: &TextLayout,
    look: &TextLook,
    origin: Point,
    frame_width: f32,
    alignment: TextAlignment,
) -> Vec<Command> {
    let mut commands = Vec::new();

    for (index, line) in layout.lines().iter().enumerate() {
        let left = origin.x + layout.line_offset(index, frame_width, alignment);
        let top = origin.y + line.bounds.top + line.bounds.text_top;

        for stretch in stretches(&line.glyphs, left, look, layout.font_size()) {
            let Some(fill) = stretch.look.background else {
                continue;
            };
            let rect = Rect::new(
                stretch.left - BACKGROUND_PAD,
                top + 1.0,
                stretch.width + 2.0 * BACKGROUND_PAD,
                (line.bounds.text_height - 2.0).max(0.0),
            );

            commands.push(rectangle(rect, BACKGROUND_RADIUS, ShapeStyle::Color(fill)));
        }
    }

    commands
}

/// A line of `width` points from `left` on, whose top is on the pixel at `top`.
fn line_command(
    decoration: &TextDecoration,
    fill: &ShapeStyle,
    left: f32,
    top: f32,
    width: f32,
    scale: f32,
) -> Option<Command> {
    let thickness = decoration.style.width;

    if !thickness.is_finite() || thickness <= 0.0 || width <= 0.0 {
        return None;
    }

    let top = snap(top, scale);
    let fill = decoration
        .color
        .map_or_else(|| fill.clone(), ShapeStyle::Color);

    if decoration.style.dash.is_empty() && !decoration.style.double {
        return Some(rectangle(Rect::new(left, top, width, thickness), 0.0, fill));
    }

    // The caps are within the line.
    let cap = match decoration.style.cap {
        LineCap::Butt => 0.0,
        _ => thickness / 2.0,
    };
    let mut line = Path::new();

    line.move_to(Point::new(cap, thickness / 2.0));
    line.line_to(Point::new((width - cap).max(cap), thickness / 2.0));

    let tolerance = 0.25 / scale.max(1.0);
    let outline = line.stroked(&decoration.style, tolerance);

    Some(Command::Path(PathCommand {
        polygons: Arc::new(outline.flatten(tolerance)),
        bounds: outline.bounds(),
        // A gradient goes over all of the line, as it does over a solid one.
        paint_bounds: Some(Rect::new(0.0, 0.0, width, thickness)),
        scale: 1.0,
        offset: Point::new(left, top),
        fill,
        rule: FillRule::NonZero,
    }))
}

/// The underlines and the lines through the text of the runs that have them, in the fill of the
/// run unless they have a color: a line along each stretch of a run on a line, on the pixel the baseline's
/// place gives at `scale`. They go over the backgrounds, under the glyphs.
pub fn run_lines(
    layout: &TextLayout,
    look: &TextLook,
    origin: Point,
    frame_width: f32,
    alignment: TextAlignment,
    scale: f32,
) -> Vec<Command> {
    let mut commands = Vec::new();
    let mut emit = |left: f32,
                    width: f32,
                    baseline: f32,
                    look: &RunLook,
                    text_scale: f32,
                    fill: &ShapeStyle| {
        let strike = baseline - STRIKE_HEIGHT * text_scale * layout.font_ascent();
        let lines = [
            (&look.underline, baseline + UNDERLINE_OFFSET),
            // A thicker one has its middle where a thin one has it.
            (
                &look.strikethrough,
                look.strikethrough
                    .as_ref()
                    .map_or(strike, |line| strike - (line.style.width - 1.0) / 2.0),
            ),
        ];

        for (line, top) in lines {
            commands.extend(
                line.as_ref()
                    .and_then(|line| line_command(line, fill, left, top, width, scale)),
            );
        }
    };
    // The lines of the text itself.
    let own = look.of(0);
    let has_line = own.underline.is_some() || own.strikethrough.is_some();

    for (index, line) in layout.lines().iter().enumerate() {
        let left = origin.x + layout.line_offset(index, frame_width, alignment);
        let baseline = layout.baseline(index, origin.y, scale);

        if look.runs.is_empty() {
            if has_line {
                emit(left, line.width, baseline, &own, 1.0, &look.fill);
            }
            continue;
        }

        for stretch in stretches(&line.glyphs, left, look, layout.font_size()) {
            emit(
                stretch.left,
                stretch.width,
                baseline,
                &stretch.look,
                stretch.scale,
                &stretch.fill,
            );
        }

        if has_line && let (Some(first), Some(last)) = (line.ellipsis.first(), line.ellipsis.last())
        {
            let width = (last.x + last.advance - first.x).max(0.0);

            emit(left + first.x, width, baseline, &own, 1.0, &look.fill);
        }
    }

    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::GlyphRun;
    use elg_geometry::StrokeStyle;
    use elg_text::{
        FieldKind, FontDescription, FontId, FontLibrary, LayoutOptions, Placeholder, StyledRun,
        Weight,
    };

    const FONT: &[u8] = include_bytes!("../../../elg-text/tests/data/NotoSans-Regular-golden.ttf");
    const SIZE: f32 = 15.0;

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

    fn width_of(library: &FontLibrary, font: FontId, text: &str) -> f32 {
        library.shape(font, text, SIZE).unwrap().width()
    }

    const RED: Color = Color::new(1.0, 0.0, 0.0, 1.0);
    const BLUE: Color = Color::new(0.0, 0.0, 1.0, 1.0);

    fn decorated() -> RunLook {
        RunLook {
            fill: Some(ShapeStyle::Color(RED)),
            background: Some(BLUE),
            underline: Some(TextDecoration::default()),
            strikethrough: Some(TextDecoration::default()),
        }
    }

    fn rects(commands: &[Command]) -> Vec<&RectCommand> {
        commands
            .iter()
            .map(|command| match command {
                Command::Rect(rect) => rect,
                other => panic!("not a rectangle: {other:?}"),
            })
            .collect()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn the_glyphs_of_a_run_are_in_its_colour_and_those_of_the_same_colour_are_one_run() {
        let (library, font) = setup();
        let runs = [StyledRun::new(3..5, font)];
        let layout = library
            .layout_runs("ab cd ef", &runs, &LayoutOptions::new(font, SIZE))
            .unwrap();
        let looks = [RunLook {
            fill: Some(ShapeStyle::Color(RED)),
            ..RunLook::default()
        }];
        let look = TextLook::with_runs(BLUE, &looks);

        let commands = GlyphRun::from_layout_with(
            &library,
            &layout,
            FieldKind::Multi,
            &look,
            Point::default(),
            200.0,
            TextAlignment::Leading,
            1.0,
        );
        let colours: Vec<(ShapeStyle, usize)> = commands
            .iter()
            .map(|command| match command {
                Command::Glyphs(run) => (run.fill.clone(), run.glyphs.len()),
                other => panic!("{other:?}"),
            })
            .collect();

        // "ab" and "ef" in blue, and the two letters of the run in red.
        assert_eq!(
            colours,
            [(ShapeStyle::Color(BLUE), 4), (ShapeStyle::Color(RED), 2)]
        );
    }

    #[test]
    fn a_placeholder_draws_nothing_even_where_the_font_draws_its_missing_glyph() {
        // The font of the tests that has an outline for glyph 0, the one that stands in for a
        // character the font lacks.
        let mut library = FontLibrary::new();
        let font = library
            .register(
                include_bytes!("../../../elg-text/tests/data/Primary.ttf").as_slice(),
                0,
                FontDescription {
                    family: "Primary".into(),
                    weight: Weight::REGULAR,
                    italic: false,
                },
            )
            .unwrap();

        assert!(
            library.ink_bounds(font, 0, SIZE).is_some(),
            "glyph 0 has ink in this font"
        );

        let mut run = StyledRun::new(1..2, font);
        run.placeholder = Some(Placeholder::wide(2.0 * SIZE));

        let layout = library
            .layout_runs("a b", &[run], &LayoutOptions::new(font, SIZE))
            .unwrap();
        let commands = GlyphRun::from_layout_with(
            &library,
            &layout,
            FieldKind::Multi,
            &TextLook::plain(RED),
            Point::default(),
            200.0,
            TextAlignment::Leading,
            1.0,
        );

        let drawn: usize = commands
            .iter()
            .map(|command| match command {
                Command::Glyphs(run) => run.glyphs.len(),
                _ => 0,
            })
            .sum();

        // The two letters, and not the room between them.
        assert_eq!(drawn, 2);
    }

    #[test]
    fn a_background_and_the_lines_are_where_the_text_is_at_either_scale() {
        for scale in [1.0, 1.5] {
            let (library, font) = setup();
            let runs = [StyledRun::new(3..5, font)];
            let layout = library
                .layout_runs("ab cd", &runs, &LayoutOptions::new(font, SIZE))
                .unwrap();
            let looks = [decorated()];
            let look = TextLook::with_runs(BLUE, &looks);
            let origin = Point::new(10.0, 4.0);
            let before = width_of(&library, font, "ab ");
            let own = width_of(&library, font, "cd");

            let backgrounds =
                run_backgrounds(&layout, &look, origin, 200.0, TextAlignment::Leading);
            let lines = run_lines(&layout, &look, origin, 200.0, TextAlignment::Leading, scale);
            let backgrounds = rects(&backgrounds);
            let lines = rects(&lines);

            assert_eq!(backgrounds.len(), 1);
            assert_eq!(lines.len(), 2);

            let background = backgrounds[0];

            assert!(near(background.rect.x, 10.0 + before - 2.0));
            assert!(near(background.rect.y, 4.0 + 1.0));
            assert!(near(background.rect.width, own + 4.0));
            assert!(near(background.rect.height, layout.line_height() - 2.0));
            assert_eq!(background.radii, CornerRadii::all(3.0));
            assert_eq!(background.fill, ShapeStyle::Color(BLUE));

            let baseline = layout.baseline(0, 4.0, scale);
            let snapped = |y: f32| (y * scale).round() / scale;
            let underline = lines[0];
            let strike = lines[1];

            assert!(near(underline.rect.x, 10.0 + before));
            assert!(near(underline.rect.width, own));
            assert!(near(underline.rect.y, snapped(baseline + 2.0)), "{scale}");
            assert!(near(underline.rect.height, 1.0));
            assert!(near(
                strike.rect.y,
                snapped(baseline - 0.3 * layout.ascent())
            ));
            // The lines are in the colour of the run, not of the text.
            assert_eq!(underline.fill, ShapeStyle::Color(RED));
            assert_eq!(strike.fill, ShapeStyle::Color(RED));
        }
    }

    #[test]
    fn a_run_that_wraps_has_a_stretch_on_each_line_and_the_spaces_that_hang_are_not_in_one() {
        let (library, font) = setup();
        let text = "ab cd ef";
        let runs = [StyledRun::new(0..8, font)];
        let mut options = LayoutOptions::new(font, SIZE);

        // Room for "ab cd" and not for "ab cd ef".
        options.max_width = Some(width_of(&library, font, "ab cd") + 1.0);

        let layout = library.layout_runs(text, &runs, &options).unwrap();
        let looks = [RunLook {
            underline: Some(TextDecoration::default()),
            ..RunLook::default()
        }];
        let look = TextLook::with_runs(BLUE, &looks);
        let lines = run_lines(
            &layout,
            &look,
            Point::default(),
            200.0,
            TextAlignment::Leading,
            1.0,
        );
        let lines = rects(&lines);

        assert_eq!(lines.len(), 2);
        // The first stops after "cd": the space after it hangs and is not underlined.
        assert!(near(lines[0].rect.width, width_of(&library, font, "ab cd")));
        assert!(near(lines[1].rect.width, width_of(&library, font, "ef")));
        assert!(lines[1].rect.y > lines[0].rect.y);
    }

    #[test]
    fn a_run_at_its_own_size_is_drawn_and_struck_through_at_that_size() {
        let (library, font) = setup();
        let runs = [StyledRun {
            size: Some(2.0 * SIZE),
            ..StyledRun::new(3..5, font)
        }];
        let layout = library
            .layout_runs("ab cd", &runs, &LayoutOptions::new(font, SIZE))
            .unwrap();
        let commands = GlyphRun::from_layout_with(
            &library,
            &layout,
            FieldKind::Multi,
            &TextLook::plain(RED),
            Point::default(),
            200.0,
            TextAlignment::Leading,
            1.0,
        );
        let sizes: Vec<(f32, usize)> = commands
            .iter()
            .map(|command| match command {
                Command::Glyphs(run) => (run.size, run.glyphs.len()),
                other => panic!("{other:?}"),
            })
            .collect();

        assert_eq!(sizes, [(SIZE, 2), (2.0 * SIZE, 2)]);

        let looks = [RunLook {
            strikethrough: Some(TextDecoration::default()),
            ..RunLook::default()
        }];
        let lines = run_lines(
            &layout,
            &TextLook::with_runs(BLUE, &looks),
            Point::default(),
            200.0,
            TextAlignment::Leading,
            1.0,
        );
        let baseline = layout.baseline(0, 0.0, 1.0);
        let height = STRIKE_HEIGHT * 2.0 * layout.font_ascent();

        assert!(near(rects(&lines)[0].rect.y, (baseline - height).round()));
    }

    #[test]
    fn beside_a_higher_placeholder_a_background_is_as_high_as_the_text_and_no_line_goes_under_it() {
        let (library, font) = setup();
        let room = StyledRun {
            placeholder: Some(Placeholder {
                width: 40.0,
                height: 100.0,
                baseline: None,
            }),
            ..StyledRun::new(3..4, font)
        };
        let runs = [StyledRun::new(0..2, font), room];
        let layout = library
            .layout_runs("ab -", &runs, &LayoutOptions::new(font, SIZE))
            .unwrap();
        let looks = [RunLook {
            background: Some(BLUE),
            ..RunLook::default()
        }];
        let look = TextLook {
            underline: Some(TextDecoration::default()),
            ..TextLook::with_runs(RED, &looks)
        };
        let commands = run_backgrounds(
            &layout,
            &look,
            Point::default(),
            200.0,
            TextAlignment::Leading,
        );
        let background = rects(&commands)[0].rect;

        assert!(near(background.height, layout.line_height() - 2.0));
        assert!(near(
            background.y + background.height / 2.0,
            layout.height() / 2.0
        ));

        let commands = run_lines(
            &layout,
            &look,
            Point::default(),
            200.0,
            TextAlignment::Leading,
            1.0,
        );
        let text = layout.lines()[0].glyphs[3].x;

        assert!(
            rects(&commands)
                .iter()
                .all(|line| line.rect.x + line.rect.width <= text + 1e-3)
        );
    }

    #[test]
    fn text_with_no_decorations_makes_no_rectangles() {
        let (library, font) = setup();
        let runs = [StyledRun::new(0..2, font)];
        let layout = library
            .layout_runs("ab cd", &runs, &LayoutOptions::new(font, SIZE))
            .unwrap();
        let looks = [RunLook {
            fill: Some(ShapeStyle::Color(RED)),
            ..RunLook::default()
        }];
        let look = TextLook::with_runs(BLUE, &looks);

        assert!(
            run_backgrounds(
                &layout,
                &look,
                Point::default(),
                100.0,
                TextAlignment::Leading
            )
            .is_empty()
        );
        assert!(
            run_lines(
                &layout,
                &look,
                Point::default(),
                100.0,
                TextAlignment::Leading,
                1.0
            )
            .is_empty()
        );
    }

    #[test]
    fn plain_text_look_draws_underline_strikethrough_and_respects_line_spacing() {
        let (library, font) = setup();
        let mut options = LayoutOptions::new(font, SIZE);
        options.line_spacing = 8.0;

        let layout = library.layout("ab\ncd", &options).unwrap();
        let look = TextLook::decorated(
            RED,
            Some(TextDecoration::default()),
            Some(TextDecoration::default()),
        );
        let lines = run_lines(
            &layout,
            &look,
            Point::new(4.0, 2.0),
            100.0,
            TextAlignment::Leading,
            1.0,
        );
        let lines = rects(&lines);

        // Two lines * (underline + strikethrough) = 4 rules.
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].fill, ShapeStyle::Color(RED));
        assert!(near(lines[0].rect.width, layout.lines()[0].width));
        assert!(near(lines[2].rect.width, layout.lines()[1].width));
        assert!(near(
            lines[2].rect.y - lines[0].rect.y,
            layout.baseline(1, 2.0, 1.0) - layout.baseline(0, 2.0, 1.0)
        ));

        // Run backgrounds also advance by `line_step` when `line_spacing` is set.
        let runs = [StyledRun::new(0..5, font)];
        let styled = library.layout_runs("ab\ncd", &runs, &options).unwrap();
        let looks = [RunLook {
            background: Some(BLUE),
            ..RunLook::default()
        }];
        let bg_look = TextLook::with_runs(RED, &looks);
        let bgs = run_backgrounds(
            &styled,
            &bg_look,
            Point::new(0.0, 0.0),
            100.0,
            TextAlignment::Leading,
        );
        let bgs = rects(&bgs);
        assert_eq!(bgs.len(), 2);
        assert!(near(bgs[1].rect.y - bgs[0].rect.y, styled.line_step()));

        // Explicit tall line height must keep strikethrough anchored to natural font ascent,
        // not shifted upward by half-leading.
        let mut tall_opts = LayoutOptions::new(font, SIZE);
        tall_opts.line_height = Some(60.0);
        let tall = library.layout("ab", &tall_opts).unwrap();
        let tall_lines = run_lines(
            &tall,
            &TextLook::decorated(RED, None, Some(TextDecoration::default())),
            Point::default(),
            100.0,
            TextAlignment::Leading,
            1.0,
        );
        let tall_strike = rects(&tall_lines)[0];
        let tall_baseline = tall.baseline(0, 0.0, 1.0);
        assert!(near(
            tall_strike.rect.y,
            (tall_baseline - 0.3 * tall.font_ascent()).round()
        ));
    }

    #[test]
    fn a_line_has_the_color_and_the_style_it_is_given() {
        let (library, font) = setup();
        let layout = library
            .layout("ab", &LayoutOptions::new(font, SIZE))
            .unwrap();
        let width = layout.lines()[0].width;
        let drawn = |underline: Option<TextDecoration>, strikethrough: Option<TextDecoration>| {
            run_lines(
                &layout,
                &TextLook::decorated(RED, underline, strikethrough),
                Point::new(4.0, 0.0),
                100.0,
                TextAlignment::Leading,
                1.0,
            )
        };
        let line = |color: Option<Color>, style: StrokeStyle| Some(TextDecoration { color, style });

        // In a color of its own, and as thick as it is told, from where a thin one starts.
        let thin = drawn(line(None, StrokeStyle::solid(1.0)), None);
        let thick = drawn(line(Some(BLUE), StrokeStyle::solid(3.0)), None);
        let (thin, thick) = (rects(&thin)[0], rects(&thick)[0]);

        assert_eq!(thin.fill, ShapeStyle::Color(RED));
        assert_eq!(thick.fill, ShapeStyle::Color(BLUE));
        assert!(near(thick.rect.y, thin.rect.y) && near(thick.rect.height, 3.0));

        // One through the text has its middle where a thin one has it.
        let middle = |width: f32| {
            let lines = drawn(None, line(None, StrokeStyle::solid(width)));
            let rect = rects(&lines)[0].rect;

            rect.y + rect.height / 2.0
        };

        assert!(near(middle(1.0), middle(3.0)));

        // Dashes and dots are as many outlines, between the ends of the text.
        for (style, count) in [
            (
                StrokeStyle::dashed(1.0, 3.0, 2.0),
                ((width - 3.0) / 5.0).ceil() as usize + 1,
            ),
            (
                StrokeStyle::dotted(1.0, 2.0),
                ((width - 1.0) / 3.0).floor() as usize + 1,
            ),
            (StrokeStyle::double(3.0), 2),
        ] {
            let lines = drawn(line(Some(BLUE), style.clone()), None);
            let [Command::Path(path)] = &lines[..] else {
                panic!("{lines:?}");
            };

            assert_eq!(path.polygons.len(), count, "{style:?}");
            assert_eq!(path.fill, ShapeStyle::Color(BLUE));
            assert!(near(path.offset.x, 4.0) && near(path.offset.y, thin.rect.y));
            assert!(path.bounds.x >= -0.01 && path.bounds.max_x() <= width + 0.01);
        }

        // One that has no width is not there.
        assert!(drawn(line(None, StrokeStyle::solid(0.0)), None).is_empty());
    }

    #[test]
    fn an_ellipsis_has_the_lines_of_the_text_and_not_those_of_a_run() {
        let (library, font) = setup();
        let runs = [StyledRun::new(0..3, font)];
        let options = LayoutOptions {
            max_width: Some(width_of(&library, font, "abc def")),
            line_limit: Some(1),
            ..LayoutOptions::new(font, SIZE)
        };
        let layout = library
            .layout_runs("abc def ghi jkl", &runs, &options)
            .unwrap();
        let looks = [RunLook {
            underline: Some(TextDecoration::default()),
            ..RunLook::default()
        }];
        let lines = |look: &TextLook| {
            run_lines(
                &layout,
                look,
                Point::default(),
                300.0,
                TextAlignment::Leading,
                1.0,
            )
            .len()
        };
        let mut look = TextLook::with_runs(RED, &looks);

        assert!(!layout.lines()[0].ellipsis.is_empty());
        assert_eq!(lines(&look), 1, "that of the run");

        look.underline = Some(TextDecoration::default());
        assert_eq!(
            lines(&look),
            3,
            "of the run, of what is after it, and of the ellipsis"
        );
    }
}
