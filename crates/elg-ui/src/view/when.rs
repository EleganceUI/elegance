//! A view that is there while a condition holds: it takes no room, draws nothing and is not hit while
//! it is not.

use crate::environment::prop::{IntoProp, Prop};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};

/// `content` while `shown` is true, and nothing while it is not. What is not shown is still made, and
/// is kept, so that what it holds is as it was when it shows again.
pub fn when(shown: impl IntoProp<bool>, content: impl IntoView) -> View {
    View::new(When {
        shown: shown.into_prop(),
        content: content.into_view(),
    })
}

struct When {
    shown: Prop<bool>,
    content: View,
}

impl ViewNode for When {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<When>())
            .is_some_and(|other| self.shown == other.shown && self.content.same_as(&other.content))
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(WhenElement { shown: true });

        context.bind_as(
            id,
            "shown",
            self.shown.clone(),
            |element: &mut WhenElement, shown| {
                if element.shown == shown {
                    return Change::None;
                }

                element.shown = shown;

                Change::Layout
            },
        );

        crate::view::update::watch_owned_children(context, id);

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
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<When>()) else {
            return false;
        };

        context.rebind::<WhenElement, bool>(id, "shown", self.shown.clone())
            && crate::view::update::update_only_child(&self.content, &old.content, id, context)
    }
}

struct WhenElement {
    shown: bool,
}

impl WhenElement {
    fn content(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        if !self.shown {
            return None;
        }

        layout.children(id).first().copied()
    }
}

impl ElementKind for WhenElement {
    fn name(&self) -> &'static str {
        "When"
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        self.content(layout, id).map_or(Size::default(), |content| {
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
        if let Some(content) = self.content(layout, id) {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        self.content(layout, id)
    }

    fn is_hidden(&self) -> bool {
        !self.shown
    }

    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        if !self.shown {
            info.hidden = true;
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(content) = self.content(layout, id) {
            layout.paint(content, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        self.content(layout, id)
            .is_some_and(|content| layout.hit_test(content, point, path))
    }
}
