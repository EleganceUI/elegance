//! Colour glyphs: glyphs that a font draws as fills of other glyphs' outlines (the COLR and CPAL
//! tables), with solid colours or gradients, moved by transforms.
//!
//! A colour glyph is read once into a [`ColourGlyph`]: the fills that draw it, bottom first, in em
//! units with y growing downward, as they are drawn at any size. A fill of an outline in one colour
//! with no transform is [`ColourFill::Layer`], drawn like a glyph of text. The others are
//! [`ColourFill::Path`], the outline flattened and moved by its transform, with the paint.
//!
//! What is drawn follows what the C++ does: the innermost clip is the outline that is filled, a
//! sweep gradient is its average colour, compositing is drawing over, and the repeat and reflect
//! modes of a gradient are drawn as pad. Limits keep a font from making a glyph without end.

use crate::{FontId, FontLibrary};
use elg_geometry::{Path, Point, Polyline, Rect};
use std::sync::Arc;
use ttf_parser::colr::{ClipBox, CompositeMode, Paint, Painter};
use ttf_parser::{GlyphId, OutlineBuilder, RgbaColor, Transform};

/// The most fills of one glyph that are read, and how deep transforms and clips may nest.
const MAX_FILLS: usize = 512;
const MAX_DEPTH: usize = 24;

/// How close the flattened outline of a fill stays to the curve, in ems.
const TOLERANCE: f32 = 0.002;

/// What stands for the colour of the text while a glyph is painted: its red, green and blue tell a
/// colour that is the text's from one that a palette holds. Its opacity is the paint's.
const TEXT_COLOUR: RgbaColor = RgbaColor {
    red: 1,
    green: 2,
    blue: 3,
    alpha: 255,
};

/// A colour, or the colour of the text, and how opaque it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColourColour {
    /// Red, green and blue; `None` for the colour of the text.
    pub rgb: Option<[u8; 3]>,
    /// The opacity, 0 to 1, that multiplies the opacity of the text.
    pub alpha: f32,
}

/// A colour at a place along a gradient, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColourStop {
    pub offset: f32,
    pub color: ColourColour,
}

/// What a fill is filled with. Places are in ems, y down.
#[derive(Debug, Clone, PartialEq)]
pub enum ColourPaint {
    Solid(ColourColour),
    /// From `start` to `end`.
    Linear {
        start: (f32, f32),
        end: (f32, f32),
        stops: Vec<ColourStop>,
    },
    /// Rings around `center` from `start_radius` to `end_radius`.
    Radial {
        center: (f32, f32),
        start_radius: f32,
        end_radius: f32,
        stops: Vec<ColourStop>,
    },
}

/// One thing that a colour glyph is drawn with.
#[derive(Debug, Clone, PartialEq)]
pub enum ColourFill {
    /// The outline of a glyph of the font in one colour: drawn from the atlas, as text is.
    Layer { glyph: u32, color: ColourColour },
    /// An outline, flattened, in ems with y down, and the box around it.
    Path {
        polygons: Arc<Vec<Polyline>>,
        bounds: Rect,
        paint: ColourPaint,
    },
}

/// A colour glyph: the fills that draw it, bottom first.
#[derive(Debug, Clone, PartialEq)]
pub struct ColourGlyph {
    pub fills: Vec<ColourFill>,
}

impl ColourGlyph {
    /// About how many bytes the glyph takes, mostly the points of its outlines.
    pub(crate) fn bytes(&self) -> usize {
        let fill = |fill: &ColourFill| match fill {
            ColourFill::Layer { .. } => std::mem::size_of::<ColourFill>(),
            ColourFill::Path {
                polygons, paint, ..
            } => {
                let points: usize = polygons.iter().map(|line| line.points.len()).sum();
                let stops = match paint {
                    ColourPaint::Solid(_) => 0,
                    ColourPaint::Linear { stops, .. } | ColourPaint::Radial { stops, .. } => {
                        stops.len() * std::mem::size_of::<ColourStop>()
                    }
                };

                std::mem::size_of::<ColourFill>()
                    + points * std::mem::size_of::<elg_geometry::Point>()
                    + polygons.len() * std::mem::size_of::<Polyline>()
                    + stops
            }
        };

        std::mem::size_of::<Self>() + self.fills.iter().map(fill).sum::<usize>()
    }
}

/// A transform of the plane as `[a, b, c, d, e, f]`: `x' = a x + c y + e`, `y' = b x + d y + f`.
type Affine = [f32; 6];

const IDENTITY: Affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn apply(t: &Affine, (x, y): (f32, f32)) -> (f32, f32) {
    (t[0] * x + t[2] * y + t[4], t[1] * x + t[3] * y + t[5])
}

/// The transform that does `inner` and then `outer`.
fn compose(outer: &Affine, inner: &Affine) -> Affine {
    [
        outer[0] * inner[0] + outer[2] * inner[1],
        outer[1] * inner[0] + outer[3] * inner[1],
        outer[0] * inner[2] + outer[2] * inner[3],
        outer[1] * inner[2] + outer[3] * inner[3],
        outer[0] * inner[4] + outer[2] * inner[5] + outer[4],
        outer[1] * inner[4] + outer[3] * inner[5] + outer[5],
    ]
}

/// How much a transform scales lengths on average.
fn mean_scale(t: &Affine) -> f32 {
    (t[0] * t[3] - t[1] * t[2]).abs().sqrt()
}

/// Draws an outline into a path moved by a transform, in ems with y down.
struct Outline<'t> {
    path: Path,
    transform: &'t Affine,
    units: f32,
}

impl Outline<'_> {
    fn point(&self, x: f32, y: f32) -> Point {
        let (x, y) = apply(self.transform, (x, y));

        Point::new(x / self.units, -y / self.units)
    }
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);

        self.path.move_to(to);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);

        self.path.line_to(to);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (control, to) = (self.point(x1, y1), self.point(x, y));

        self.path.quad_to(control, to);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (first, second, to) = (self.point(x1, y1), self.point(x2, y2), self.point(x, y));

        self.path.cubic_to(first, second, to);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

/// Reads the fills of a glyph as ttf-parser paints it.
struct Collector<'f> {
    face: &'f ttf_parser::Face<'f>,
    units: f32,
    fills: Vec<ColourFill>,
    /// The outline that the next paint fills, and where.
    outline: Option<GlyphId>,
    /// The clips that are in force: the outline and the transform it was clipped with; `None` for a
    /// clip box, which does not change what is filled.
    clips: Vec<Option<(GlyphId, Affine)>>,
    transforms: Vec<Affine>,
    current: Affine,
    /// Whether something was painted that cannot be drawn: with no outline to fill.
    unsupported: bool,
}

impl Collector<'_> {
    fn colour(&self, color: RgbaColor) -> ColourColour {
        let text = (color.red, color.green, color.blue)
            == (TEXT_COLOUR.red, TEXT_COLOUR.green, TEXT_COLOUR.blue);

        ColourColour {
            rgb: (!text).then_some([color.red, color.green, color.blue]),
            alpha: f32::from(color.alpha) / 255.0,
        }
    }

    fn stops(&self, stops: impl Iterator<Item = ttf_parser::colr::ColorStop>) -> Vec<ColourStop> {
        stops
            .map(|stop| ColourStop {
                offset: stop.stop_offset,
                color: self.colour(stop.color),
            })
            .collect()
    }

    /// A place of the glyph's coordinates, moved by the transform now in force, in ems with y down.
    fn place(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = apply(&self.current, (x, y));

        (x / self.units, -y / self.units)
    }

    /// The paint as ems with y down, with the transform now in force applied to what it places.
    fn paint_of(&self, paint: &Paint<'_>) -> ColourPaint {
        match paint {
            Paint::Solid(color) => ColourPaint::Solid(self.colour(*color)),
            Paint::LinearGradient(gradient) => {
                let stops = self.stops(gradient.stops(0, &[]));
                let from = self.place(gradient.x0, gradient.y0);
                let to = self.place(gradient.x1, gradient.y1);
                let turn = self.place(gradient.x2, gradient.y2);

                ColourPaint::Linear {
                    start: from,
                    end: along_normal(from, to, turn),
                    stops,
                }
            }
            Paint::RadialGradient(gradient) => {
                let stops = self.stops(gradient.stops(0, &[]));
                let scale = mean_scale(&self.current) / self.units;

                // Two circles are drawn as rings around the end one.
                ColourPaint::Radial {
                    center: self.place(gradient.x1, gradient.y1),
                    start_radius: gradient.r0 * scale,
                    end_radius: gradient.r1 * scale,
                    stops,
                }
            }
            Paint::SweepGradient(gradient) => {
                let stops = self.stops(gradient.stops(0, &[]));

                ColourPaint::Solid(average(&stops))
            }
        }
    }

    /// The outline of `glyph` moved by `transform`, flattened.
    fn polygons(&self, glyph: GlyphId, transform: &Affine) -> Option<(Arc<Vec<Polyline>>, Rect)> {
        let mut outline = Outline {
            path: Path::new(),
            transform,
            units: self.units,
        };

        self.face.outline_glyph(glyph, &mut outline)?;

        let polygons = outline.path.flatten(TOLERANCE);
        let mut points = polygons.iter().flat_map(|line| line.points.iter());
        let first = points.next()?;
        let (mut low, mut high) = (*first, *first);

        for point in points {
            low = Point::new(low.x.min(point.x), low.y.min(point.y));
            high = Point::new(high.x.max(point.x), high.y.max(point.y));
        }

        let bounds = Rect::new(low.x, low.y, high.x - low.x, high.y - low.y);

        Some((Arc::new(polygons), bounds))
    }
}

/// The end of a linear gradient that runs along the normal of the line from `from` to `turn`: where
/// `to` falls on it. With `turn` on `from` the line from `from` to `to` is the gradient's.
fn along_normal(from: (f32, f32), to: (f32, f32), turn: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (turn.0 - from.0, turn.1 - from.1);
    let length = dx.hypot(dy);

    if length < 1e-6 {
        return to;
    }

    let normal = (-dy / length, dx / length);
    let reach = (to.0 - from.0) * normal.0 + (to.1 - from.1) * normal.1;

    (from.0 + normal.0 * reach, from.1 + normal.1 * reach)
}

/// The colour that is the mean of the stops.
fn average(stops: &[ColourStop]) -> ColourColour {
    let count = stops.len().max(1) as f32;
    let mut rgb = [0.0_f32; 3];
    let mut alpha = 0.0;
    let mut text = false;

    for stop in stops {
        match stop.color.rgb {
            Some(color) => {
                for (sum, channel) in rgb.iter_mut().zip(color) {
                    *sum += f32::from(channel);
                }
            }
            None => text = true,
        }

        alpha += stop.color.alpha;
    }

    ColourColour {
        rgb: (!text).then(|| rgb.map(|sum| (sum / count).round() as u8)),
        alpha: alpha / count,
    }
}

impl<'a> Painter<'a> for Collector<'_> {
    fn outline_glyph(&mut self, glyph_id: GlyphId) {
        self.outline = Some(glyph_id);
    }

    fn paint(&mut self, paint: Paint<'a>) {
        if self.fills.len() >= MAX_FILLS {
            return;
        }

        // What is filled: the innermost clip's outline where it was clipped, or the last outline.
        let clip = self.clips.iter().rev().find_map(|clip| *clip);
        let Some((glyph, transform)) = clip.or(self.outline.map(|glyph| (glyph, self.current)))
        else {
            self.unsupported = true;

            return;
        };

        let paint = self.paint_of(&paint);

        if let ColourPaint::Solid(color) = paint
            && transform == IDENTITY
        {
            self.fills.push(ColourFill::Layer {
                glyph: u32::from(glyph.0),
                color,
            });

            return;
        }

        let Some((polygons, bounds)) = self.polygons(glyph, &transform) else {
            return;
        };

        self.fills.push(ColourFill::Path {
            polygons,
            bounds,
            paint,
        });
    }

    fn push_clip(&mut self) {
        let clip = self.outline.map(|glyph| (glyph, self.current));

        if self.clips.len() >= MAX_DEPTH {
            self.unsupported = true;
        }

        self.clips.push(clip);
    }

    fn push_clip_box(&mut self, _: ClipBox) {
        self.clips.push(None);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    // What is composited is drawn over, as the C++ does.
    fn push_layer(&mut self, _: CompositeMode) {}

    fn pop_layer(&mut self) {}

    fn push_transform(&mut self, transform: Transform) {
        if self.transforms.len() >= MAX_DEPTH {
            self.unsupported = true;

            return;
        }

        let inner = [
            transform.a,
            transform.b,
            transform.c,
            transform.d,
            transform.e,
            transform.f,
        ];

        self.transforms.push(self.current);
        self.current = compose(&self.current, &inner);
    }

    fn pop_transform(&mut self) {
        if let Some(before) = self.transforms.pop() {
            self.current = before;
        }
    }
}

/// How many bytes of colour glyphs are kept, unless the library is told otherwise.
const DEFAULT_COLOUR_BUDGET: usize = 16 * 1024 * 1024;

/// How colour glyphs are drawn, once read: by font and glyph, `None` for one that is not.
pub(crate) type ColourCache = crate::cache::ByteLru<ColourGlyph, DEFAULT_COLOUR_BUDGET>;

impl FontLibrary {
    /// Sets how many bytes of colour glyphs (the outlines of their fills) are kept, instead of
    /// 16 MB. What is let go, the one used longest ago first, is read again when it is asked for.
    pub fn set_colour_glyph_budget(&self, bytes: usize) {
        self.colour.set_budget(bytes);
    }

    /// How `glyph` of `font` is drawn in colour, or `None` when it is not a colour glyph or its
    /// colours cannot be read. Read once, and kept.
    pub fn colour_glyph(&self, font: FontId, glyph: u32) -> Option<Arc<ColourGlyph>> {
        let entry = self.fonts.get(font.0 as usize)?;

        if !entry.loaded()?.has_colr {
            return None;
        }

        if let Some(known) = self.colour.get((font, glyph)) {
            return known;
        }

        let made = self.read_colour_glyph(font, glyph).map(Arc::new);
        let bytes = made.as_ref().map_or(0, |drawn| drawn.bytes());

        self.colour.put((font, glyph), made.clone(), bytes);

        made
    }

    fn read_colour_glyph(&self, font: FontId, glyph: u32) -> Option<ColourGlyph> {
        let entry = self.fonts.get(font.0 as usize)?;
        let face = entry.face()?;
        let id = GlyphId(u16::try_from(glyph).ok()?);
        let mut collector = Collector {
            face: &face,
            units: entry.loaded()?.metrics.units_per_em,
            fills: Vec::new(),
            outline: None,
            clips: Vec::new(),
            transforms: Vec::new(),
            current: IDENTITY,
            unsupported: false,
        };

        face.paint_color_glyph(id, 0, TEXT_COLOUR, &mut collector)?;

        (!collector.unsupported && !collector.fills.is_empty()).then_some(ColourGlyph {
            fills: collector.fills,
        })
    }
}
