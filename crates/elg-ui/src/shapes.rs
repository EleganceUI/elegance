//! Shapes, which fill what they are offered, and where they are hit.

use crate::layout::Layout;
use crate::prop::{IntoProp, Prop};
use crate::tree::{ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{CornerRadii, FillRule, Path, Point, ProposedSize, Rect, Size, StrokeStyle};
use elg_paint::{Color, ShapeStyle};
use std::rc::Rc;

/// What a shape reports when nothing is proposed.
const DEFAULT_IDEAL_SIZE: Size = Size::new(10.0, 10.0);

/// How finely outlines are cut into straight lines to tell what is inside: a quarter point.
const FLATTEN_TOLERANCE: f32 = 0.25;

/// Where the outline of a path shape comes from.
pub(crate) struct ShapePath {
    path: Path,
    view_box: Option<Rect>,
    builder: Option<Box<dyn Fn(Rect) -> Path>>,
    rule: FillRule,
}

/// What a shape is the outline of.
#[derive(Clone)]
pub(crate) enum ShapeKind {
    Rectangle,
    RoundedRectangle(CornerRadii),
    Capsule,
    Circle,
    Path(Rc<ShapePath>),
}

/// A line along the edge of a shape.
#[derive(Clone)]
pub(crate) struct ShapeStroke {
    #[expect(dead_code, reason = "painting, which is next, reads it")]
    color: Prop<Color>,
    width: f32,
    /// On the edge; if not, inside it.
    centered: bool,
    style: StrokeStyle,
}

/// Options of a shape made of a path.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PathShapeOptions {
    /// The path's own coordinate box, as in SVG: the path is scaled to fit the frame, keeping its
    /// aspect ratio, and centred. Without it, coordinates are points from the frame's corner. A box
    /// with no width or height counts as none.
    pub view_box: Option<Rect>,
    /// Which points the outline encloses.
    pub fill_rule: FillRule,
}

/// A shape that fills the frame it is given: the whole proposal, and 10 points in a dimension the
/// proposal leaves open. It is an immutable description: filling or stroking it makes another.
#[derive(Clone)]
pub struct Shape {
    kind: ShapeKind,
    fill: Option<Prop<ShapeStyle>>,
    stroke: Option<ShapeStroke>,
}

impl Shape {
    fn of(kind: ShapeKind) -> Self {
        Self {
            kind,
            fill: None,
            stroke: None,
        }
    }

    pub fn rectangle() -> Self {
        Self::of(ShapeKind::Rectangle)
    }

    /// A rectangle with the same rounding on every corner, at most half its shorter side.
    pub fn rounded_rectangle(radius: f32) -> Self {
        Self::rounded_rectangle_radii(CornerRadii::all(radius))
    }

    /// A rectangle with a radius for each corner, each at most half its shorter side.
    pub fn rounded_rectangle_radii(radii: CornerRadii) -> Self {
        Self::of(ShapeKind::RoundedRectangle(radii))
    }

    /// A rectangle with fully rounded ends along its shorter side.
    pub fn capsule() -> Self {
        Self::of(ShapeKind::Capsule)
    }

    /// The largest circle that fits, centred.
    pub fn circle() -> Self {
        Self::of(ShapeKind::Circle)
    }

    /// A vector path. Every subpath counts as closed for filling.
    pub fn path(path: Path, options: PathShapeOptions) -> Self {
        Self::of(ShapeKind::Path(Rc::new(ShapePath {
            path,
            view_box: options.view_box,
            builder: None,
            rule: options.fill_rule,
        })))
    }

    /// A shape whose path depends on its frame, made again for each size. `path` is given the
    /// frame as a rectangle at the origin and returns the path in points from the frame's corner.
    pub fn custom(path: impl Fn(Rect) -> Path + 'static, fill_rule: FillRule) -> Self {
        Self::of(ShapeKind::Path(Rc::new(ShapePath {
            path: Path::new(),
            view_box: None,
            builder: Some(Box::new(path)),
            rule: fill_rule,
        })))
    }

    /// Fills the shape, instead of any fill before. A shape with neither fill nor stroke takes the
    /// foreground; one with a stroke is not filled unless asked to be.
    pub fn fill(mut self, style: impl IntoProp<ShapeStyle>) -> Self {
        self.fill = Some(style.into_prop());

        self
    }

    /// A line of `width` points along the edge, half of it outside.
    pub fn stroke(self, color: impl IntoProp<Color>, width: f32) -> Self {
        self.stroke_styled(
            color,
            StrokeStyle {
                width,
                ..StrokeStyle::default()
            },
        )
    }

    /// A line with caps, joins and dashes along the edge, half of it outside.
    pub fn stroke_styled(mut self, color: impl IntoProp<Color>, style: StrokeStyle) -> Self {
        self.stroke = Some(ShapeStroke {
            color: color.into_prop(),
            width: style.width,
            centered: true,
            style,
        });

        self
    }

    /// A line of `width` points inside the edge. A path has no inside to move it to: its line is
    /// on the edge.
    pub fn stroke_border(mut self, color: impl IntoProp<Color>, width: f32) -> Self {
        self.stroke = Some(ShapeStroke {
            color: color.into_prop(),
            width,
            centered: false,
            style: StrokeStyle {
                width,
                ..StrokeStyle::default()
            },
        });

        self
    }

    pub(crate) fn kind(&self) -> &ShapeKind {
        &self.kind
    }
}

/// What can be made into a shape: shapes, and the plain ones named by a type.
pub trait IntoShape {
    fn into_shape(self) -> Shape;
}

impl IntoShape for Shape {
    fn into_shape(self) -> Shape {
        self
    }
}

/// A rectangle that fills its frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rectangle;

/// A rectangle with fully rounded ends.
#[derive(Debug, Clone, Copy, Default)]
pub struct Capsule;

/// The largest circle that fits.
#[derive(Debug, Clone, Copy, Default)]
pub struct Circle;

impl IntoShape for Rectangle {
    fn into_shape(self) -> Shape {
        Shape::rectangle()
    }
}

impl IntoShape for Capsule {
    fn into_shape(self) -> Shape {
        Shape::capsule()
    }
}

impl IntoShape for Circle {
    fn into_shape(self) -> Shape {
        Shape::circle()
    }
}

/// Filling and stroking, for anything that is a shape.
pub trait ShapeExt: IntoShape + Sized {
    fn fill(self, style: impl IntoProp<ShapeStyle>) -> Shape {
        self.into_shape().fill(style)
    }

    fn stroke(self, color: impl IntoProp<Color>, width: f32) -> Shape {
        self.into_shape().stroke(color, width)
    }

    fn stroke_border(self, color: impl IntoProp<Color>, width: f32) -> Shape {
        self.into_shape().stroke_border(color, width)
    }
}

impl<S: IntoShape> ShapeExt for S {}

impl IntoView for Shape {
    fn into_view(self) -> View {
        View::new(self)
    }
}

macro_rules! shape_view {
    ($($name:ident),*) => {$(
        impl IntoView for $name {
            fn into_view(self) -> View {
                self.into_shape().into_view()
            }
        }
    )*};
}

shape_view!(Rectangle, Capsule, Circle);

/// The rectangle and rounding a shape occupies inside `frame`.
pub(crate) fn shape_outline(kind: &ShapeKind, frame: Rect) -> (Rect, CornerRadii) {
    match kind {
        ShapeKind::Path(_) | ShapeKind::Rectangle => (frame, CornerRadii::default()),
        ShapeKind::RoundedRectangle(radii) => (frame, *radii),
        ShapeKind::Capsule => (frame, CornerRadii::all(frame.width.min(frame.height) / 2.0)),
        ShapeKind::Circle => {
            let d = frame.width.min(frame.height);
            let rect = Rect::new(
                frame.x + (frame.width - d) / 2.0,
                frame.y + (frame.height - d) / 2.0,
                d,
                d,
            );

            (rect, CornerRadii::all(d / 2.0))
        }
    }
}

/// Whether `point` is inside a rounded rectangle. Each radius is at most half the shorter side, so
/// one that is too large makes the corner as round as it can be.
fn outline_contains(rect: Rect, radii: CornerRadii, point: Point) -> bool {
    if point.x < rect.x || point.y < rect.y || point.x >= rect.max_x() || point.y >= rect.max_y() {
        return false;
    }

    let max_radius = 0.5 * rect.width.min(rect.height);
    let centre = rect.center();

    let in_corner = |radius: f32, cx: f32, cy: f32| {
        let radius = radius.clamp(0.0, max_radius);
        let left = cx < centre.x;
        let top = cy < centre.y;
        let x = if left {
            rect.x + radius
        } else {
            rect.max_x() - radius
        };
        let y = if top {
            rect.y + radius
        } else {
            rect.max_y() - radius
        };
        let beyond_x = if left { point.x < x } else { point.x > x };
        let beyond_y = if top { point.y < y } else { point.y > y };

        if !beyond_x || !beyond_y {
            // Not in this corner's square.
            return true;
        }

        let (dx, dy) = (point.x - x, point.y - y);

        dx * dx + dy * dy <= radius * radius
    };

    in_corner(radii.top_left, rect.x, rect.y)
        && in_corner(radii.top_right, rect.max_x(), rect.y)
        && in_corner(radii.bottom_right, rect.max_x(), rect.max_y())
        && in_corner(radii.bottom_left, rect.x, rect.max_y())
}

/// A rounded rectangle as a path, with a radius per corner.
fn rounded_rect_path(r: Rect, radii: CornerRadii) -> Path {
    const KAPPA: f32 = 0.552_284_8;

    let max_radius = r.width.min(r.height) / 2.0;
    let clamp = |radius: f32| radius.clamp(0.0, max_radius);
    let (tl, tr, br, bl) = (
        clamp(radii.top_left),
        clamp(radii.top_right),
        clamp(radii.bottom_right),
        clamp(radii.bottom_left),
    );

    let mut path = Path::new();

    path.move_to(Point::new(r.x + tl, r.y))
        .line_to(Point::new(r.max_x() - tr, r.y));

    if tr > 0.0 {
        path.cubic_to(
            Point::new(r.max_x() - tr * (1.0 - KAPPA), r.y),
            Point::new(r.max_x(), r.y + tr * (1.0 - KAPPA)),
            Point::new(r.max_x(), r.y + tr),
        );
    }

    path.line_to(Point::new(r.max_x(), r.max_y() - br));

    if br > 0.0 {
        path.cubic_to(
            Point::new(r.max_x(), r.max_y() - br * (1.0 - KAPPA)),
            Point::new(r.max_x() - br * (1.0 - KAPPA), r.max_y()),
            Point::new(r.max_x() - br, r.max_y()),
        );
    }

    path.line_to(Point::new(r.x + bl, r.max_y()));

    if bl > 0.0 {
        path.cubic_to(
            Point::new(r.x + bl * (1.0 - KAPPA), r.max_y()),
            Point::new(r.x, r.max_y() - bl * (1.0 - KAPPA)),
            Point::new(r.x, r.max_y() - bl),
        );
    }

    path.line_to(Point::new(r.x, r.y + tl));

    if tl > 0.0 {
        path.cubic_to(
            Point::new(r.x, r.y + tl * (1.0 - KAPPA)),
            Point::new(r.x + tl * (1.0 - KAPPA), r.y),
            Point::new(r.x + tl, r.y),
        );
    }

    path.close();

    path
}

type Polygons = Vec<Vec<Point>>;

/// A path cut into polygons. A subpath of fewer than three points encloses nothing.
fn polygons_of(path: &Path) -> Polygons {
    path.flatten(FLATTEN_TOLERANCE)
        .into_iter()
        .filter(|line| line.points.len() >= 3)
        .map(|line| line.points)
        .collect()
}

fn polygons_contain(polygons: &Polygons, p: Point, rule: FillRule) -> bool {
    let mut winding = 0_i32;

    for polygon in polygons {
        for (i, &a) in polygon.iter().enumerate() {
            let b = polygon[(i + 1) % polygon.len()];
            let side = (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);

            if a.y <= p.y {
                if b.y > p.y && side > 0.0 {
                    winding += 1;
                }
            } else if b.y <= p.y && side < 0.0 {
                winding -= 1;
            }
        }
    }

    match rule {
        FillRule::NonZero => winding != 0,
        FillRule::EvenOdd => winding % 2 != 0,
    }
}

/// The outline of the shape as a path, for a frame `local` at the origin.
fn shape_path(kind: &ShapeKind, local: Rect) -> Path {
    let ShapeKind::Path(source) = kind else {
        let (rect, radii) = shape_outline(kind, local);

        return rounded_rect_path(rect, radii);
    };

    if let Some(builder) = &source.builder {
        return builder(local);
    }

    match source.view_box {
        // The box fits the frame, keeping its aspect ratio, centred.
        Some(box_) if box_.width > 0.0 && box_.height > 0.0 => {
            let k = (local.width / box_.width).min(local.height / box_.height);
            let dx = (local.width - box_.width * k) / 2.0 - box_.x * k;
            let dy = (local.height - box_.height * k) / 2.0 - box_.y * k;

            source.path.transformed(k, k, dx, dy)
        }
        _ => source.path.clone(),
    }
}

/// What a shape remembers of the polygons it was last asked about, for the size of its frame.
#[derive(Default)]
pub(crate) struct AreaCache {
    size: Option<Size>,
    polygons: Rc<Polygons>,
}

impl AreaCache {
    fn polygons(&mut self, size: Size, make: impl FnOnce() -> Polygons) -> Rc<Polygons> {
        if self.size != Some(size) {
            self.polygons = Rc::new(make());
            self.size = Some(size);
        }

        self.polygons.clone()
    }
}

impl ShapeKind {
    /// Whether `point` is inside the shape placed in `frame`: by its outline for the rounded
    /// rectangles, and by its path and fill rule for paths.
    pub(crate) fn contains(&self, point: Point, frame: Rect, cache: &mut AreaCache) -> bool {
        let ShapeKind::Path(source) = self else {
            let (rect, radii) = shape_outline(self, frame);

            return outline_contains(rect, radii, point);
        };

        let local = Rect::new(0.0, 0.0, frame.width, frame.height);
        let polygons = cache.polygons(frame.size(), || polygons_of(&shape_path(self, local)));

        polygons_contain(
            &polygons,
            Point::new(point.x - frame.x, point.y - frame.y),
            source.rule,
        )
    }
}

struct ShapeElement {
    kind: ShapeKind,
    filled: bool,
    stroke: Option<ShapeStroke>,
    fill_area: AreaCache,
    stroke_area: AreaCache,
}

impl ShapeElement {
    /// Whether it is drawn through paths: paths, and dashed lines of any shape.
    fn uses_path(&self) -> bool {
        matches!(self.kind, ShapeKind::Path(_))
            || self
                .stroke
                .as_ref()
                .is_some_and(|s| !s.style.dash.is_empty())
    }

    fn hit_stroke_path(&mut self, point: Point, frame: Rect) -> bool {
        let Some(stroke) = &self.stroke else {
            return false;
        };

        let local = Rect::new(0.0, 0.0, frame.width, frame.height);
        let kind = &self.kind;

        let polygons = self.stroke_area.polygons(frame.size(), || {
            let mut line = shape_path(kind, local);

            if !stroke.centered && !matches!(kind, ShapeKind::Path(_)) {
                // Inside the edge: the outline taken in by half the width.
                let (rect, radii) = shape_outline(kind, local);
                let half = stroke.width / 2.0;
                let shrink = |r: f32| if r > 0.0 { (r - half).max(0.0) } else { 0.0 };

                line = rounded_rect_path(
                    rect.inset(half),
                    CornerRadii {
                        top_left: shrink(radii.top_left),
                        top_right: shrink(radii.top_right),
                        bottom_right: shrink(radii.bottom_right),
                        bottom_left: shrink(radii.bottom_left),
                    },
                );
            }

            polygons_of(&line.stroked(&stroke.style, FLATTEN_TOLERANCE))
        });

        polygons_contain(
            &polygons,
            Point::new(point.x - frame.x, point.y - frame.y),
            FillRule::NonZero,
        )
    }
}

impl ElementKind for ShapeElement {
    fn name(&self) -> &'static str {
        "Shape"
    }

    /// Exactly what is proposed, and the ideal size where nothing is: no other minimum or maximum
    /// than what is asked.
    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        proposal.replacing_unspecified(DEFAULT_IDEAL_SIZE)
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        _path: &mut Vec<ElementId>,
    ) -> bool {
        let frame = layout.frame_of(id);

        // Filled, or with neither fill nor line (which fills with the foreground): hit inside.
        if (self.filled || self.stroke.is_none())
            && self.kind.contains(point, frame, &mut self.fill_area)
        {
            return true;
        }

        let Some(stroke) = &self.stroke else {
            return false;
        };

        if self.uses_path() {
            return self.hit_stroke_path(point, frame);
        }

        // A shape with only a line is hit on the line, so that it does not block what it outlines.
        let (rect, radii) = shape_outline(&self.kind, frame);
        let outer_grow = if stroke.centered {
            stroke.width / 2.0
        } else {
            0.0
        };
        let inner_shrink = if stroke.centered {
            stroke.width / 2.0
        } else {
            stroke.width
        };
        let adjust = |radii: CornerRadii, delta: f32| {
            let r = |value: f32| {
                if value > 0.0 {
                    (value + delta).max(0.0)
                } else {
                    0.0
                }
            };

            CornerRadii {
                top_left: r(radii.top_left),
                top_right: r(radii.top_right),
                bottom_right: r(radii.bottom_right),
                bottom_left: r(radii.bottom_left),
            }
        };

        outline_contains(rect.inset(-outer_grow), adjust(radii, outer_grow), point)
            && !outline_contains(
                rect.inset(inner_shrink),
                adjust(radii, -inner_shrink),
                point,
            )
    }
}

impl ViewNode for Shape {
    fn lower(&self, context: &LowerContext) -> ElementId {
        context.tree().insert(ShapeElement {
            kind: self.kind.clone(),
            filled: self.fill.is_some(),
            stroke: self.stroke.clone(),
            fill_area: AreaCache::default(),
            stroke_area: AreaCache::default(),
        })
    }
}
