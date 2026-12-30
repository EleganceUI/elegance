//! Floating content: what is shown above the views of a window, near one of them, such as a menu, a
//! popover or a tooltip. This is where it is put.

pub(crate) mod alert;
pub(crate) mod floating_layer;
pub(crate) mod floating_view;
pub(crate) mod opened_at;
pub(crate) mod opened_from;
pub(crate) mod popover;
pub(crate) mod popup_host;
pub(crate) mod sheet;
pub(crate) mod tooltip;

use crate::environment::prop::{IntoProp, Number, Prop};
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

/// What floating content does while it is open and there is no room left for it on its side of the anchor, because the
/// anchor moved or it grew. The side that it opens on is one with room either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FloatingOverflow {
    /// It stops at the edge of the area, over the anchor if it has to, and does not jump.
    #[default]
    Clamp,
    /// It goes to the opposite side, or the other end of the anchor, if it fits there: for what must not cover the
    /// anchor, such as suggestions for what is being typed in it.
    Flip,
}

/// Where floating content goes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FloatingPlacement {
    /// The side of the anchor it is on, and the opposite one when there is no room as it opens.
    pub edge: FloatingEdge,
    pub alignment: FloatingAlignment,
    /// What it does when the room on that side runs out while it is open.
    pub overflow: FloatingOverflow,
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
    /// It closes once nothing of the view that it is near is in sight, as when that is scrolled away. Opened for a view
    /// that is out of sight, it stays until that was seen.
    pub out_of_sight: bool,
}

impl Default for FloatingDismiss {
    fn default() -> Self {
        Self {
            outside_click: true,
            escape: true,
            out_of_sight: true,
        }
    }
}

#[crate::dot_helpers]
impl FloatingDismiss {
    /// Closed by nothing but the app.
    pub const NEVER: Self = Self {
        outside_click: false,
        escape: false,
        out_of_sight: false,
    };

    /// Whether a press outside closes it.
    pub fn outside_click(mut self, closes: bool) -> Self {
        self.outside_click = closes;

        self
    }

    /// Whether Escape closes it.
    pub fn escape(mut self, closes: bool) -> Self {
        self.escape = closes;

        self
    }

    /// Whether it closes once nothing of the view that it is near is in sight.
    pub fn out_of_sight(mut self, closes: bool) -> Self {
        self.out_of_sight = closes;

        self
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

    /// What it does when the room on that side runs out while it is open.
    pub fn overflow(mut self, overflow: impl Into<FloatingOverflow>) -> Self {
        self.overflow = overflow.into();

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

/// Wraps `content` in the standard floating card chrome: rounded clip, `Surface` fill, `Outline`
/// border, and theme-aware [`panel_shadow`].
pub(crate) fn floating_card(
    content: crate::view::View,
    radius: f32,
    shadow_radius: f32,
) -> crate::view::View {
    use crate::ext::StyleExt;
    use crate::graphics::shapes::Shape;
    use crate::styles::theme::ThemeColor;

    let shape = Shape::rounded_rectangle(radius);

    content
        .clip_shape(shape.clone())
        .background_in(ThemeColor::Surface, shape.clone())
        .overlay(shape.stroke_border(ThemeColor::Outline, 1.0))
        .shadow(popover::panel_shadow(shadow_radius))
}

/// How floating content is shown.
#[derive(Clone, Default)]
pub struct FloatingOptions {
    pub placement: FloatingPlacement,
    /// The place in the view that it is near instead of all of it.
    pub at: Option<Prop<Rect>>,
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

    /// What it does when the room on that side runs out while it is open.
    pub fn overflow(mut self, overflow: impl Into<FloatingOverflow>) -> Self {
        let overflow = overflow.into();

        self.placement.overflow = overflow;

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

    /// The place in the view that it is near instead of all of it, from the top left corner of the view: a word, or a
    /// point of a chart. It goes with a place that moves while it is open, and is dismissed as for a view when that is
    /// scrolled out of sight.
    pub fn at(mut self, at: impl IntoProp<Rect>) -> Self {
        self.at = Some(at.into_prop());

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

    /// What closes it.
    pub fn dismiss(mut self, dismiss: impl Into<FloatingDismiss>) -> Self {
        self.dismiss = dismiss.into();

        self
    }
}

/// Where content of `size` goes by `anchor`, inside `area`. It is on the edge that `placement`
/// says, or on the opposite one if it does not fit there and does there; lined up with the anchor
/// along that edge, at the other end of it if it does not fit one way and does the other; moved by the
/// offset; and then kept inside `area`.
///
/// Content that stays open while its anchor moves or its size changes is placed with a [`FloatingSide`] instead.
pub fn place_floating(
    size: Size,
    anchor: Rect,
    placement: &FloatingPlacement,
    area: Rect,
) -> Point {
    FloatingSide::default().place(size, anchor, placement, area)
}

/// The side of its anchor that floating content is on while it is open. It is chosen as the content opens and kept as
/// the anchor moves and as the content grows, unless [`FloatingOverflow::Flip`] lets it change where there is no room
/// left.
#[derive(Debug, Clone, Copy, Default)]
pub struct FloatingSide {
    /// The edge and the alignment that there was room for.
    chosen: Option<(FloatingEdge, FloatingAlignment)>,
}

impl FloatingSide {
    /// Where content of `size` goes by `anchor`, inside `area`: the first time that it has a size as
    /// [`place_floating`] says, which chooses the side, and from then on by that side. What else `placement` says can
    /// change while the content is open.
    pub fn place(
        &mut self,
        size: Size,
        anchor: Rect,
        placement: &FloatingPlacement,
        area: Rect,
    ) -> Point {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        let size = Size::new(finite(size.width).max(0.0), finite(size.height).max(0.0));
        let [anchor, area] = [anchor, area].map(|rect| {
            Rect::new(
                finite(rect.x),
                finite(rect.y),
                finite(rect.width).max(0.0),
                finite(rect.height).max(0.0),
            )
        });
        let (edge, alignment) = self.chosen.unwrap_or((placement.edge, placement.alignment));
        let mut placement = FloatingPlacement {
            edge,
            alignment,
            overflow: placement.overflow,
            spacing: finite(placement.spacing),
            offset: Point::new(finite(placement.offset.x), finite(placement.offset.y)),
            position: placement
                .position
                .filter(|p| p.x.is_finite() && p.y.is_finite()),
        };

        if self.chosen.is_none() || placement.overflow == FloatingOverflow::Flip {
            placement = with_room(size, anchor, placement, area);
        }

        // Content that has yet to come would fit anywhere.
        if size.width > 0.0 && size.height > 0.0 {
            self.chosen = Some((placement.edge, placement.alignment));
        }

        let origin = match placement.position {
            Some(position) => Point::new(anchor.x + position.x, anchor.y + position.y),
            None => beside(size, anchor, &placement),
        };

        // Inside the area, and at its start where it does not fit.
        let max_x = area.x.max(area.max_x() - size.width);
        let max_y = area.y.max(area.max_y() - size.height);

        Point::new(
            finite(origin.x + placement.offset.x).clamp(area.x, max_x),
            finite(origin.y + placement.offset.y).clamp(area.y, max_y),
        )
    }
}

/// `placement` with the opposite edge, and the other end of the anchor along it, where content of `size` only fits
/// there.
fn with_room(
    size: Size,
    anchor: Rect,
    placement: FloatingPlacement,
    area: Rect,
) -> FloatingPlacement {
    let vertical = matches!(placement.edge, FloatingEdge::Bottom | FloatingEdge::Top);
    let fits_on = |edge: FloatingEdge| {
        let at = beside(size, anchor, &FloatingPlacement { edge, ..placement });

        match edge {
            FloatingEdge::Bottom => at.y + size.height <= area.max_y(),
            FloatingEdge::Top => at.y >= area.y,
            FloatingEdge::Trailing => at.x + size.width <= area.max_x(),
            FloatingEdge::Leading => at.x >= area.x,
        }
    };
    let fits_at = |alignment: FloatingAlignment| {
        let at = beside(
            size,
            anchor,
            &FloatingPlacement {
                alignment,
                ..placement
            },
        );
        let (start, end) = if vertical {
            (at.x >= area.x, at.x + size.width <= area.max_x())
        } else {
            (at.y >= area.y, at.y + size.height <= area.max_y())
        };

        // From the start of the anchor on, it can only reach past the end of the area, and the other way round.
        match alignment {
            FloatingAlignment::Start => end,
            FloatingAlignment::End => start,
            FloatingAlignment::Center => true,
        }
    };
    let other_end = match placement.alignment {
        FloatingAlignment::Start => FloatingAlignment::End,
        FloatingAlignment::Center => FloatingAlignment::Center,
        FloatingAlignment::End => FloatingAlignment::Start,
    };
    let opposite = placement.edge.opposite();

    FloatingPlacement {
        edge: if !fits_on(placement.edge) && fits_on(opposite) {
            opposite
        } else {
            placement.edge
        },
        alignment: if !fits_at(placement.alignment) && fits_at(other_end) {
            other_end
        } else {
            placement.alignment
        },
        ..placement
    }
}

/// Where content of `size` goes on the edge of `anchor` that `placement` says, whether or not there is room.
fn beside(size: Size, anchor: Rect, placement: &FloatingPlacement) -> Point {
    let spacing = placement.spacing;
    let along = |start: f32, extent: f32, length: f32| match placement.alignment {
        FloatingAlignment::Start => start,
        FloatingAlignment::Center => start + (extent - length) / 2.0,
        FloatingAlignment::End => start + extent - length,
    };
    let x = along(anchor.x, anchor.width, size.width);
    let y = along(anchor.y, anchor.height, size.height);

    match placement.edge {
        FloatingEdge::Bottom => Point::new(x, anchor.max_y() + spacing),
        FloatingEdge::Top => Point::new(x, anchor.y - spacing - size.height),
        FloatingEdge::Trailing => Point::new(anchor.max_x() + spacing, y),
        FloatingEdge::Leading => Point::new(anchor.x - spacing - size.width, y),
    }
}
