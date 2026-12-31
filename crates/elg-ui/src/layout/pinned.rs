//! Views that stay in sight at an edge of their scroll view, for as long as what they are in is in sight.

use crate::environment::prop::{IntoProp, Prop};
use crate::graphics::paint::{DisplayList, translate};
use crate::layout::Layout;
use crate::scroll::{ScrollInfo, ScrollInfoKey};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::update::{update_only_child, watch_owned_children};
use crate::view::{LowerContext, View, ViewNode};
use elg_geometry::{Edges, LayoutDirection, Point, ProposedSize, Rect, Size};
use elg_reactive::untrack;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

/// How a view is pinned: `.pinned(.top, inset: 8)`.
#[derive(Clone)]
pub struct PinnedOptions {
    /// What is left clear between the edge of the scroll view and the view that is pinned there.
    pub inset: Prop<f32>,
}

impl Default for PinnedOptions {
    fn default() -> Self {
        Self {
            inset: Prop::Value(0.0),
        }
    }
}

#[crate::dot_helpers]
impl PinnedOptions {
    /// What is left clear between the edge and the view, as for one that is pinned there already.
    pub fn inset(mut self, inset: impl IntoProp<f32>) -> Self {
        self.inset = inset.into_prop();

        self
    }
}

/// Where a view is that is pinned to edges of the scroll view around it. All of it is in the space that the content of the
/// scroll view is laid out in.
#[derive(Default)]
pub(crate) struct Pin {
    pub(crate) info: Option<Rc<dyn ScrollInfo>>,
    pub(crate) edges: Edges,
    pub(crate) inset: f32,
    pub(crate) direction: LayoutDirection,
    /// Where it is laid out.
    pub(crate) frame: Rect,
    /// What it does not leave.
    pub(crate) room: Rect,
}

impl Pin {
    /// How far the view is drawn from where it is laid out, by what the scroll view shows right now.
    pub(crate) fn offset(&self) -> Point {
        let Some(info) = self.info.as_ref().filter(|_| self.edges != Edges::NONE) else {
            return Point::default();
        };
        let seen = info.drawn_visible_rect();
        let (left, right) = match self.direction {
            LayoutDirection::LeftToRight => (Edges::LEADING, Edges::TRAILING),
            LayoutDirection::RightToLeft => (Edges::TRAILING, Edges::LEADING),
        };
        let (frame, room) = (self.frame, self.room);

        Point::new(
            self.shift(
                (frame.x, frame.max_x()),
                (room.x, room.max_x()),
                (seen.x, seen.max_x()),
                (left, right),
            ),
            self.shift(
                (frame.y, frame.max_y()),
                (room.y, room.max_y()),
                (seen.y, seen.max_y()),
                (Edges::TOP, Edges::BOTTOM),
            ),
        )
    }

    /// The same along one axis, each of them from where it starts to where it ends.
    fn shift(
        &self,
        frame: (f32, f32),
        room: (f32, f32),
        seen: (f32, f32),
        edges: (Edges, Edges),
    ) -> f32 {
        let further = (seen.0 + self.inset - frame.0).min(room.1 - frame.1);
        let back = (seen.1 - self.inset - frame.1).max(room.0 - frame.0);

        if self.edges.contains(edges.0) && further.is_finite() && further > 0.0 {
            further
        } else if self.edges.contains(edges.1) && back.is_finite() && back < 0.0 {
            back
        } else {
            0.0
        }
    }
}

/// Draws the view in it where it is pinned, and moves hit testing and `content_offset` with that, so that buttons, hover,
/// focus rings and drag areas in it stay aligned.
pub(crate) struct PinnedElement {
    pub(crate) pin: Rc<RefCell<Pin>>,
    /// Whether it stays in what lays it out. A lazy list says itself what its headers do not leave.
    pub(crate) finds_room: bool,
}

impl PinnedElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    /// Looks where it is now, and what it is in.
    fn look(&self, layout: &Layout<'_>, id: ElementId) {
        if !self.finds_room {
            return;
        }

        let scroll = self.pin.borrow().info.as_ref().and_then(|info| info.id());
        let (frame, room) = (layout.frame_of(id), layout.frame_around(id, scroll));
        let mut pin = self.pin.borrow_mut();

        pin.frame = frame;
        pin.room = room;
    }

    fn is_pinned(&self) -> bool {
        self.pin.borrow().edges != Edges::NONE
    }
}

impl ElementKind for PinnedElement {
    fn name(&self) -> &'static str {
        "Pinned"
    }

    fn content_offset(&self) -> Point {
        self.pin.borrow().offset()
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        Self::content(layout, id)
    }

    /// In front of the views beside it, which it is over while the scroll view is further along.
    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        let own = Self::content(layout, id).map_or(0.0, |content| layout.z_index(content));

        if own == 0.0 && self.is_pinned() {
            1.0
        } else {
            own
        }
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::content(layout, id).map_or(Size::default(), |content| {
            layout.size_that_fits(content, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = Self::content(layout, id) {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }

        if self.finds_room {
            self.pin.borrow_mut().direction = layout.layout_direction();
        }

        self.look(layout, id);
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let Some(content) = Self::content(layout, id) else {
            return;
        };

        self.look(layout, id);

        let shift = self.pin.borrow().offset();

        if shift.x == 0.0 && shift.y == 0.0 {
            layout.paint(content, list);

            return;
        }

        let mut inner = list.scratch();

        layout.paint(content, &mut inner);
        translate(&mut inner.commands, shift.x, shift.y);
        list.pass_rings_of(&mut inner, shift);
        list.absorb(&inner);
        list.commands.extend(inner.commands);
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let Some(content) = Self::content(layout, id) else {
            return false;
        };

        self.look(layout, id);

        let shift = self.pin.borrow().offset();
        let shifted = Point::new(point.x - shift.x, point.y - shift.y);

        layout.hit_test(content, shifted, path)
    }
}

/// `content`, pinned to `edges` of the scroll view that it is in.
pub(crate) struct Pinned {
    pub(crate) content: View,
    pub(crate) edges: Prop<Edges>,
    pub(crate) options: PinnedOptions,
}

impl ViewNode for Pinned {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<Self>())
            .is_some_and(|other| {
                self.edges == other.edges
                    && self.options.inset == other.options.inset
                    && self.content.same_as(&other.content)
            })
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(PinnedElement {
            pin: Rc::new(RefCell::new(Pin {
                info: untrack(|| context.environment().get::<ScrollInfoKey>()),
                ..Pin::default()
            })),
            finds_room: true,
        });

        context.bind_as(
            id,
            "edges",
            self.edges.clone(),
            |element: &mut PinnedElement, edges| {
                element.pin.borrow_mut().edges = edges;

                Change::Paint
            },
        );
        context.bind_as(
            id,
            "inset",
            self.options.inset.clone(),
            |element: &mut PinnedElement, inset| {
                element.pin.borrow_mut().inset = if inset.is_finite() { inset } else { 0.0 };

                Change::Paint
            },
        );
        watch_owned_children(context, id);

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Self>()) else {
            return false;
        };
        let info = untrack(|| context.environment().get::<ScrollInfoKey>());

        context.tree().update_kind::<PinnedElement>(id, |element| {
            element.pin.borrow_mut().info = info;

            Change::Paint
        });

        context.rebind::<PinnedElement, Edges>(id, "edges", self.edges.clone())
            && context.rebind::<PinnedElement, f32>(id, "inset", self.options.inset.clone())
            && update_only_child(&self.content, &old.content, id, context)
    }
}
