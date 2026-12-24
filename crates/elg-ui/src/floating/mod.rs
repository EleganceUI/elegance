//! Floating content: what is shown above the views of a window, near one of them, such as a menu, a
//! popover or a tooltip. This is where it is put.

pub(crate) mod alert;
pub(crate) mod floating_layer;
pub(crate) mod floating_view;
pub(crate) mod opened_at;
pub(crate) mod popover;
pub(crate) mod popup_host;
pub(crate) mod sheet;
pub(crate) mod tooltip;

use crate::environment::prop::Number;
use elg_geometry::{Point, Rect, Size};

/// The side of its anchor that floating content is put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FloatingEdge {
    #[default]
    Bottom,
    Top,
    Trailing,
    Leading,
}

impl FloatingEdge {
    fn opposite(self) -> Self {
        match self {
            Self::Bottom => Self::Top,
            Self::Top => Self::Bottom,
            Self::Trailing => Self::Leading,
            Self::Leading => Self::Trailing,
        }
    }
}

/// Where floating content is along the side of its anchor it is put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FloatingAlignment {
    /// Its start is at the start of the anchor.
    #[default]
    Start,
    Center,
    /// Its end is at the end of the anchor.
    End,
}

/// Where floating content goes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FloatingPlacement {
    /// The side of the anchor it is on, and the opposite one when there is no room.
    pub edge: FloatingEdge,
    pub alignment: FloatingAlignment,
    /// The space between it and the anchor; negative for overlapping it.
    pub spacing: f32,
    /// How far it is moved after it was placed.
    pub offset: Point,
    /// Where its leading top corner is, in the anchor's coordinates, instead of at an edge.
    pub position: Option<Point>,
}

/// Where floating content is drawn, and kept within.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FloatingBoundary {
    /// A window of its own, which can reach past the window of the app. Floating content is drawn
    /// in the window, as `Window` does, until windows of their own are made.
    #[default]
    Screen,
    /// Inside the window, above its content, and kept within it.
    Window,
    /// Inside the nearest view marked `floating_container`, or else the window: above what that
    /// view holds, under the views outside it, kept within it and clipped to it.
    Container,
}

/// What closes floating content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloatingDismiss {
    /// A press outside closes it. While it is open it takes the pointer: presses elsewhere only
    /// close it. When off, the window stays usable.
    pub outside_click: bool,
    /// Escape closes it, unless a focused view handles the key first.
    pub escape: bool,
}

impl Default for FloatingDismiss {
    fn default() -> Self {
        Self {
            outside_click: true,
            escape: true,
        }
    }
}

/// How floating content comes in and goes out: what it does, and how long it takes.
#[derive(Clone)]
pub struct PopupMotion {
    pub transition: elg_animation::Transition,
    pub animation: elg_animation::Animation,
    /// Says that there is none, as a popup's own choice over what its style says.
    none: bool,
}

impl PopupMotion {
    pub fn new(transition: elg_animation::Transition, animation: elg_animation::Animation) -> Self {
        Self {
            transition,
            animation,
            none: false,
        }
    }

    /// No motion: the popup is there at once and goes at once, whatever its style says.
    pub fn none() -> Self {
        Self {
            transition: elg_animation::Transition::identity(),
            animation: elg_animation::Animation::linear(0.0),
            none: true,
        }
    }

    /// Whether it moves anything.
    pub fn animates(&self) -> bool {
        !self.none
    }
}

#[crate::dot_helpers]
impl FloatingPlacement {
    /// The side of the view it is on.
    pub fn edge(mut self, edge: impl Into<FloatingEdge>) -> Self {
        self.edge = edge.into();

        self
    }

    /// How it lines up with the view along that side.
    pub fn alignment(mut self, alignment: impl Into<FloatingAlignment>) -> Self {
        self.alignment = alignment.into();

        self
    }

    /// The space between it and the view, in points; negative, they overlap.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.spacing = spacing.to_f32();

        self
    }

    /// How far it is moved after it was placed, in points.
    pub fn offset(mut self, offset: impl Into<Point>) -> Self {
        self.offset = offset.into();

        self
    }

    /// Where its top leading corner is, in the view's coordinates, instead of at a side.
    pub fn position(mut self, position: impl Into<Point>) -> Self {
        self.position = Some(position.into());

        self
    }
}

/// How floating content is shown.
#[derive(Clone, Default)]
pub struct FloatingOptions {
    pub placement: FloatingPlacement,
    pub boundary: FloatingBoundary,
    pub dismiss: FloatingDismiss,
    /// What it does as it comes and goes; none: it is there at once and goes at once.
    pub motion: Option<PopupMotion>,
}

#[crate::dot_helpers]
impl FloatingOptions {
    /// Where it goes, as `placement` changes the placement it has.
    pub fn placement(
        mut self,
        placement: impl FnOnce(FloatingPlacement) -> FloatingPlacement,
    ) -> Self {
        self.placement = placement(self.placement);

        self
    }

    /// The side of the view it is on.
    pub fn edge(mut self, edge: impl Into<FloatingEdge>) -> Self {
        let edge = edge.into();

        self.placement.edge = edge;

        self
    }

    /// How it lines up with the view along that side.
    pub fn alignment(mut self, alignment: impl Into<FloatingAlignment>) -> Self {
        let alignment = alignment.into();

        self.placement.alignment = alignment;

        self
    }

    /// The space between it and the view, in points.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.placement.spacing = spacing.to_f32();

        self
    }

    /// How far it is moved after it was placed, in points.
    pub fn offset(mut self, offset: impl Into<Point>) -> Self {
        let offset = offset.into();

        self.placement.offset = offset;

        self
    }

    /// Where its top leading corner is, in the view's coordinates, instead of at a side.
    pub fn position(mut self, position: impl Into<Point>) -> Self {
        let position = position.into();

        self.placement.position = Some(position);

        self
    }

    /// Where it is drawn and kept within.
    pub fn boundary(mut self, boundary: impl Into<FloatingBoundary>) -> Self {
        let boundary = boundary.into();

        self.boundary = boundary;

        self
    }

    /// What it does as it comes and goes.
    pub fn motion(mut self, motion: PopupMotion) -> Self {
        self.motion = Some(motion);

        self
    }

    /// What dismisses it.
    pub fn dismiss(mut self, dismiss: FloatingDismiss) -> Self {
        self.dismiss = dismiss;

        self
    }
}

/// Where content of `size` goes by `anchor`, inside `area`. It is on the edge that `placement`
/// says, or on the opposite one if it does not fit there and does there; lined up with the anchor
/// along that edge, at the other end of it if it does not fit one way and does the other; moved by the
/// offset; and then kept inside `area`.
pub fn place_floating(
    size: Size,
    anchor: Rect,
    placement: &FloatingPlacement,
    area: Rect,
) -> Point {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let size = Size::new(finite(size.width).max(0.0), finite(size.height).max(0.0));
    let anchor = Rect::new(
        finite(anchor.x),
        finite(anchor.y),
        finite(anchor.width).max(0.0),
        finite(anchor.height).max(0.0),
    );
    let area = Rect::new(
        finite(area.x),
        finite(area.y),
        finite(area.width).max(0.0),
        finite(area.height).max(0.0),
    );
    let clean_placement = FloatingPlacement {
        edge: placement.edge,
        alignment: placement.alignment,
        spacing: finite(placement.spacing),
        offset: Point::new(finite(placement.offset.x), finite(placement.offset.y)),
        position: placement
            .position
            .and_then(|p| (p.x.is_finite() && p.y.is_finite()).then_some(p)),
    };

    let mut origin = match clean_placement.position {
        Some(position) => Point::new(anchor.x + position.x, anchor.y + position.y),
        None => along_edge(size, anchor, &clean_placement, area),
    };

    origin.x = finite(origin.x + clean_placement.offset.x);
    origin.y = finite(origin.y + clean_placement.offset.y);

    // Inside the area, and at its start where it does not fit.
    let max_x = area.x.max(area.max_x() - size.width);
    let max_y = area.y.max(area.max_y() - size.height);
    origin.x = origin.x.clamp(area.x, max_x);
    origin.y = origin.y.clamp(area.y, max_y);

    origin
}

fn along_edge(size: Size, anchor: Rect, placement: &FloatingPlacement, area: Rect) -> Point {
    let spacing = placement.spacing;
    let at = |edge: FloatingEdge| match edge {
        FloatingEdge::Bottom => anchor.max_y() + spacing,
        FloatingEdge::Top => anchor.y - spacing - size.height,
        FloatingEdge::Trailing => anchor.max_x() + spacing,
        FloatingEdge::Leading => anchor.x - spacing - size.width,
    };
    let fits = |edge: FloatingEdge, at: f32| match edge {
        FloatingEdge::Bottom => at + size.height <= area.max_y(),
        FloatingEdge::Top => at >= area.y,
        FloatingEdge::Trailing => at + size.width <= area.max_x(),
        FloatingEdge::Leading => at >= area.x,
    };

    let mut edge = placement.edge;
    let mut normal = at(edge);

    if !fits(edge, normal) && fits(edge.opposite(), at(edge.opposite())) {
        edge = edge.opposite();
        normal = at(edge);
    }

    // Across: lined up with the anchor, at its other end if that fits and this does not.
    let vertical = matches!(edge, FloatingEdge::Bottom | FloatingEdge::Top);
    let (start, extent, length, area_start, area_end) = if vertical {
        (anchor.x, anchor.width, size.width, area.x, area.max_x())
    } else {
        (anchor.y, anchor.height, size.height, area.y, area.max_y())
    };
    let across = match placement.alignment {
        FloatingAlignment::Start => {
            if start + length > area_end && start + extent - length >= area_start {
                start + extent - length
            } else {
                start
            }
        }
        FloatingAlignment::Center => start + (extent - length) / 2.0,
        FloatingAlignment::End => {
            if start + extent - length < area_start && start + length <= area_end {
                start
            } else {
                start + extent - length
            }
        }
    };

    if vertical {
        Point::new(across, normal)
    } else {
        Point::new(normal, across)
    }
}
