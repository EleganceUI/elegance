//! Layouts that arrange any number of children.

use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::layout::modifiers::LayoutChild;
use crate::tree::{ElementId, ElementKind};
use crate::view::{LowerContext, View, ViewNode};
use elg_core::{AppCode, run_app_code};
use elg_geometry::{Axis, Point, ProposedSize, Rect, Size};
use std::rc::Rc;

/// Arranges the children of a view: what size they take together, and where each goes.
///
/// What a layout answers is kept for each proposal until the layout of the view or of something
/// inside it is invalidated, so it must depend on nothing but the proposal and what it asks of its
/// children.
pub trait ContainerLayout: 'static {
    /// The size the layout takes for `proposal`. Called with different proposals, and may ask the
    /// children as often as it needs: what they answer is kept.
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size;

    /// Places every child with [`LayoutChild::place`]. `bounds` has the size reported for
    /// `proposal`.
    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        children: &[LayoutChild],
    );

    /// The axis along which spacers among the children expand. Stacks have one.
    fn spacer_axis(&self) -> Option<Axis> {
        None
    }

    /// The name that a tool that shows the tree gives the view of this layout: that of its type,
    /// without its path and the word "Layout" it ends with.
    fn inspect_name(&self) -> String {
        let full = std::any::type_name::<Self>();
        let short = full.rsplit("::").next().unwrap_or(full);

        short.strip_suffix("Layout").unwrap_or(short).to_owned()
    }

    /// Whether the cells of a list among the children are the rows that a selection is of. Only
    /// stacks have rows: the cells of a grid, or of a layout of your own, are not rows, and are not
    /// given the look of one.
    fn has_rows(&self) -> bool {
        false
    }
}

/// Hosts a layout. A layout that panics is reported once, and the view then has no size and its
/// children are not placed, until the layout of it or of something inside it is invalidated.
struct ContainerElement {
    layout: Rc<dyn ContainerLayout>,
    failed: bool,
}

fn children_of(layout: &Layout<'_>, element: ElementId) -> Vec<LayoutChild> {
    layout
        .layout_children(element)
        .into_iter()
        .map(LayoutChild::new)
        .collect()
}

impl ElementKind for ContainerElement {
    fn name(&self) -> &'static str {
        "Container"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        out.name = self.layout.inspect_name();
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        if self.failed {
            return Size::default();
        }

        let children = children_of(layout, id);
        let mut size = Size::default();

        self.failed = !run_app_code(AppCode::Layout, || {
            size = self.layout.size_that_fits(layout, proposal, &children);
        });

        if self.failed { Size::default() } else { size }
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if self.failed {
            return;
        }

        let children = children_of(layout, id);

        self.failed = !run_app_code(AppCode::Layout, || {
            self.layout
                .place_children(layout, bounds, proposal, &children);
        });
    }

    fn layout_invalidated(&mut self) {
        self.failed = false;
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        // A layout that failed shows nothing this frame.
        if self.failed {
            return;
        }

        for child in layout.paint_order(id) {
            layout.paint(child, list);
        }
    }

    /// Front to back, which is the reverse of drawing.
    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let mut order: Vec<(f32, ElementId)> = layout
            .layout_children(id)
            .into_iter()
            .map(|child| (layout.z_index(child), child))
            .collect();

        order.sort_by(|a, b| a.0.total_cmp(&b.0));

        order
            .into_iter()
            .rev()
            .any(|(_, child)| layout.hit_test(child, point, path))
    }
}

struct Container {
    layout: Rc<dyn ContainerLayout>,
    children: Vec<View>,
}

impl ViewNode for Container {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(ContainerElement {
            layout: self.layout.clone(),
            failed: false,
        });

        // Spacers directly among the children grow along the layout's axis. The answer is app
        // code: a panic is reported and counts as no axis.
        let mut axis = None;

        run_app_code(AppCode::Layout, || axis = self.layout.spacer_axis());

        let inner = context.with_spacer_axis(axis);

        // Selectable rows are those of the ForEach children of a stack; the others are not rows,
        // and nothing inside them is to take the selection.
        let mut has_rows = false;

        run_app_code(AppCode::Layout, || has_rows = self.layout.has_rows());

        let for_each = has_rows && self.children.iter().any(View::is_for_each);
        let others = inner.with_rows(None);

        for child in &self.children {
            // A layout with no rows takes none of the selection into its children, and a stack
            // with a list among them takes it for the list only.
            let child = child.lower(if !has_rows || (for_each && !child.is_for_each()) {
                &others
            } else {
                &inner
            });

            context.tree().attach(id, child);
        }

        id
    }
}

/// A view that arranges `children` with `layout`.
pub fn container(layout: impl ContainerLayout, children: Vec<View>) -> View {
    View::new(Container {
        layout: Rc::new(layout),
        children,
    })
}
