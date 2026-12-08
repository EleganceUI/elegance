//! What a frame is drawn from: the commands that elements add, in painter's order, and the helpers
//! that move, measure and fade them.

use elg_display::{Command, PathCommand};
use elg_geometry::Rect;
use elg_paint::{Color, ShapeStyle};

/// The commands of one frame, in logical points, and what is known about them while they are made.
#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    /// Pixels to a point.
    pub scale: f32,
    pub commands: Vec<Command>,
    /// Something is mid-animation: the window needs another frame.
    pub animating: bool,
}

impl DisplayList {
    pub fn new(scale: f32) -> Self {
        Self {
            scale,
            commands: Vec::new(),
            animating: false,
        }
    }

    /// An empty list for something that is drawn on its own first: it draws at the same scale.
    pub(crate) fn scratch(&self) -> Self {
        Self::new(self.scale)
    }
}

/// Whether nothing of the style can be seen.
pub(crate) fn is_clear(style: &ShapeStyle) -> bool {
    match style {
        ShapeStyle::Color(color) => color.a <= 0.0,
        ShapeStyle::Linear(g) => g.stops.0.iter().all(|stop| stop.color.a <= 0.0),
        ShapeStyle::Radial(g) => g.stops.0.iter().all(|stop| stop.color.a <= 0.0),
        ShapeStyle::Elliptical(g) => g.stops.0.iter().all(|stop| stop.color.a <= 0.0),
        ShapeStyle::Angular(g) => g.stops.0.iter().all(|stop| stop.color.a <= 0.0),
        // What shows through is not faded or counted as nothing.
        ShapeStyle::Backdrop(_) => false,
    }
}

/// The style with its opacity multiplied by `opacity`. A backdrop does not fade.
pub(crate) fn with_opacity(style: &ShapeStyle, opacity: f32) -> ShapeStyle {
    let fade = |stops: &elg_paint::Stops| {
        elg_paint::Stops(
            stops
                .0
                .iter()
                .map(|stop| {
                    elg_paint::GradientStop::new(stop.color.with_opacity(opacity), stop.location)
                })
                .collect(),
        )
    };

    match style {
        ShapeStyle::Color(color) => ShapeStyle::Color(color.with_opacity(opacity)),
        ShapeStyle::Linear(g) => ShapeStyle::Linear(elg_paint::LinearGradient {
            stops: fade(&g.stops),
            ..g.clone()
        }),
        ShapeStyle::Radial(g) => ShapeStyle::Radial(elg_paint::RadialGradient {
            stops: fade(&g.stops),
            ..g.clone()
        }),
        ShapeStyle::Elliptical(g) => ShapeStyle::Elliptical(elg_paint::EllipticalGradient {
            stops: fade(&g.stops),
            ..g.clone()
        }),
        ShapeStyle::Angular(g) => ShapeStyle::Angular(elg_paint::AngularGradient {
            stops: fade(&g.stops),
            ..g.clone()
        }),
        ShapeStyle::Backdrop(backdrop) => ShapeStyle::Backdrop(*backdrop),
    }
}

/// A colour with its opacity multiplied.
pub(crate) fn faded(color: Color, opacity: f32) -> Color {
    color.with_opacity(opacity)
}

/// Moves the commands by `(dx, dy)`.
pub(crate) fn translate(commands: &mut [Command], dx: f32, dy: f32) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }

    for command in commands {
        match command {
            Command::Rect(c) => c.rect = c.rect.translated(dx, dy),
            Command::Glyphs(c) => {
                for glyph in &mut c.glyphs {
                    glyph.x += dx;
                    glyph.y += dy;
                }

                c.bounds = c.bounds.translated(dx, dy);
            }
            Command::BoxShadow(c) => c.rect = c.rect.translated(dx, dy),
            Command::InnerShadow(c) => c.rect = c.rect.translated(dx, dy),
            Command::Path(c) => {
                c.offset.x += dx;
                c.offset.y += dy;
            }
            Command::Image(c) => c.rect = c.rect.translated(dx, dy),
            Command::Video(c) => c.rect = c.rect.translated(dx, dy),
            Command::Clip(c) => {
                c.rect = c.rect.translated(dx, dy);
                translate(&mut c.children, dx, dy);
            }
            // The content of a scroll view is in its own coordinates and moves with the viewport.
            Command::Scroll(c) => c.viewport = c.viewport.translated(dx, dy),
            Command::Layer(layer) => {
                layer.bounds = layer.bounds.translated(dx, dy);

                if let Some(transform) = &mut layer.transform {
                    transform.pivot.x += dx;
                    transform.pivot.y += dy;
                }

                if let Some(mask) = &mut layer.mask {
                    translate(mask, dx, dy);
                }

                translate(&mut layer.children, dx, dy);
            }
        }
    }
}

/// The smallest rectangle that holds what the commands draw, or none if they draw nothing.
pub(crate) fn draw_bounds(commands: &[Command]) -> Option<Rect> {
    let mut bounds: Option<Rect> = None;

    let mut add = |rect: Rect| {
        bounds = Some(bounds.map_or(rect, |b| b.union(rect)));
    };

    for command in commands {
        match command {
            Command::Rect(c) => add(c.rect),
            Command::Glyphs(c) => add(c.bounds),
            Command::Path(c) => add(path_bounds(c)),
            Command::Image(c) => add(c.rect),
            Command::Video(c) => add(c.rect),
            // As far as it is drawn: four sigma, and a pixel.
            Command::BoxShadow(c) => add(c.rect.outset(2.0 * c.radius + 1.0)),
            Command::InnerShadow(c) => add(c.rect),
            Command::Clip(c) => {
                if let Some(inner) = draw_bounds(&c.children) {
                    add(inner);
                }
            }
            Command::Scroll(c) => add(c.viewport),
            Command::Layer(layer) => {
                let mut rect = layer.bounds.outset(2.0 * layer.blur);

                if let Some(shadow) = &layer.shadow {
                    let moved = layer.bounds.translated(shadow.x, shadow.y);

                    rect = rect.union(moved.outset(2.0 * shadow.radius + 1.0));
                }

                if let Some(transform) = &layer.transform {
                    rect = transformed_bounds(transform, rect);
                }

                add(rect);
            }
        }
    }

    bounds
}

fn path_bounds(path: &PathCommand) -> Rect {
    Rect::new(
        path.offset.x + path.bounds.x * path.scale,
        path.offset.y + path.bounds.y * path.scale,
        path.bounds.width * path.scale,
        path.bounds.height * path.scale,
    )
}

fn transformed_bounds(transform: &elg_paint::LayerTransform, rect: Rect) -> Rect {
    let corners = [
        elg_geometry::Point::new(rect.min_x(), rect.min_y()),
        elg_geometry::Point::new(rect.max_x(), rect.min_y()),
        elg_geometry::Point::new(rect.min_x(), rect.max_y()),
        elg_geometry::Point::new(rect.max_x(), rect.max_y()),
    ];
    let moved = corners.map(|corner| transform.apply(corner));
    let (mut x0, mut y0) = (moved[0].x, moved[0].y);
    let (mut x1, mut y1) = (x0, y0);

    for point in &moved[1..] {
        x0 = x0.min(point.x);
        y0 = y0.min(point.y);
        x1 = x1.max(point.x);
        y1 = y1.max(point.y);
    }

    Rect::new(x0, y0, x1 - x0, y1 - y0)
}
