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

// TODO(update): update in place (`ViewNode::update`): rebind the condition, and update the view that is shown where it
// is the same. Until then it is made again where its view changes.
impl ViewNode for When {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(WhenElement { shown: true });

        context.bind(
            id,
            self.shown.clone(),
            |element: &mut WhenElement, shown| {
                if element.shown == shown {
                    return Change::None;
                }

                element.shown = shown;

                Change::Layout
            },
        );

        let content = self.content.lower(context);

        context.tree().attach(id, content);

        id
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

    fn grid_cell(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> crate::stacks::grid_view::GridCell {
        self.content(layout, id)
            .map_or_else(Default::default, |content| layout.grid_cell(content))
    }

    fn pane_size(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> Option<elg_reactive::Binding<Option<f32>>> {
        self.content(layout, id)
            .and_then(|content| layout.pane_size(content))
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        self.content(layout, id)
            .map_or(0.0, |content| layout.layout_priority(content))
    }

    fn is_hidden(&self) -> bool {
        !self.shown
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        self.content(layout, id)
            .is_some_and(|content| layout.is_spacer(content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        self.content(layout, id)
            .map_or(0.0, |content| layout.z_index(content))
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
