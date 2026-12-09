//! The small symbols that built-in views use: a check mark and the chevrons. They are drawn as
//! lines in the foreground colour, so they follow the colours around them.

use crate::font::Weight;
use crate::modifiers::ViewExt;
use crate::prop::Prop;
use crate::shapes::{PathShapeOptions, Shape};
use crate::theme::ForegroundKey;
use crate::view::{IntoView, View};
use elg_geometry::{LineCap, LineJoin, Path, Point, Rect, StrokeStyle};

/// A symbol of the built-in views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Check,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ChevronUp,
}

impl Icon {
    /// The line of the symbol, in a box of 16 by 16.
    fn path(self) -> Path {
        let points: [(f32, f32); 3] = match self {
            Self::Check => [(3.0, 8.5), (6.5, 12.0), (13.0, 4.5)],
            Self::ChevronLeft => [(10.5, 2.5), (5.0, 8.0), (10.5, 13.5)],
            Self::ChevronRight => [(5.5, 2.5), (11.0, 8.0), (5.5, 13.5)],
            Self::ChevronDown => [(2.5, 5.5), (8.0, 11.0), (13.5, 5.5)],
            Self::ChevronUp => [(2.5, 10.5), (8.0, 5.0), (13.5, 10.5)],
        };
        let mut path = Path::new();

        path.move_to(Point::new(points[0].0, points[0].1));
        path.line_to(Point::new(points[1].0, points[1].1));
        path.line_to(Point::new(points[2].0, points[2].1));

        path
    }
}

/// The symbol as a square of `size` points, in the foreground colour: a heavier weight draws a
/// thicker line.
pub fn icon(icon: Icon, size: f32, weight: Weight) -> View {
    let width = if weight >= Weight::Semibold {
        size * 0.14
    } else {
        size * 0.1
    };

    Shape::path(
        icon.path(),
        PathShapeOptions {
            view_box: Some(Rect::new(0.0, 0.0, 16.0, 16.0)),
            ..PathShapeOptions::default()
        },
    )
    .stroke_styled(
        Prop::from_environment(|environment| environment.get::<ForegroundKey>()),
        StrokeStyle {
            width,
            cap: LineCap::Round,
            join: LineJoin::Round,
            ..StrokeStyle::default()
        },
    )
    .into_view()
    .frame(size, size)
}
