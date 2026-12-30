//! Grouped sections with optional headers and footers.

use crate::environment::prop::Number;
use crate::ext::BasicView;
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::layout::modifiers::LayoutChild;
use crate::stacks::{horizontal_fraction, stack_place, stack_size, vertical_fraction};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Alignment, Axis, Point, ProposedSize, Rect, Size};

/// A grouped section of views with an optional header and footer.
///
/// Inside a [`ScrollView`](crate::ScrollView), a header or a footer that is
/// [`pinned`](crate::LayoutExt::pinned) stays at the edge of the view while the section is in sight:
/// `Section(header: Text("A").pinned(.top))`.
pub struct Section {
    header: Option<View>,
    footer: Option<View>,
    content: Vec<View>,
    axis: Axis,
    spacing: Option<f32>,
    alignment: Alignment,
}

impl Default for Section {
    fn default() -> Self {
        Self::new()
    }
}

#[crate::dot_helpers]
impl Section {
    /// An empty vertical section with no header or footer.
    pub fn new() -> Self {
        Self {
            header: None,
            footer: None,
            content: Vec::new(),
            axis: Axis::Vertical,
            spacing: None,
            alignment: Alignment::CENTER,
        }
    }

    /// A vertical section with a header and a single content view.
    pub fn with_header(header: impl IntoView, content: impl IntoView) -> Self {
        Self::new().header(header).child(content)
    }

    /// Sets the section header placed before its content.
    pub fn header(mut self, header: impl IntoView) -> Self {
        self.header = Some(header.into_view());

        self
    }

    /// Sets the section footer placed after its content.
    pub fn footer(mut self, footer: impl IntoView) -> Self {
        self.footer = Some(footer.into_view());

        self
    }

    /// Appends a child view to the section body.
    pub fn child(mut self, child: impl IntoView) -> Self {
        self.content.push(child.into_view());

        self
    }

    /// Appends multiple child views to the section body.
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoView>) -> Self {
        self.content
            .extend(children.into_iter().map(IntoView::into_view));

        self
    }

    /// The gap between the header, content views, and footer.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.spacing = Some(spacing.to_f32());

        self
    }

    /// Cross-axis alignment of the section's views.
    pub fn alignment(mut self, alignment: impl Into<Alignment>) -> Self {
        self.alignment = alignment.into();

        self
    }

    /// The axis along which the section arranges its header, content, and footer.
    pub fn axis(mut self, axis: impl Into<Axis>) -> Self {
        self.axis = axis.into();

        self
    }
}

impl IntoView for Section {
    fn into_view(self) -> View {
        View::new(self)
    }
}

impl BasicView for Section {}

struct SectionElement {
    axis: Axis,
    spacing: Option<f32>,
    alignment: Alignment,
}

impl SectionElement {
    fn cross_fraction(&self) -> f32 {
        match self.axis {
            Axis::Vertical => horizontal_fraction(self.alignment.horizontal),
            Axis::Horizontal => vertical_fraction(self.alignment.vertical),
        }
    }

    fn layout_children(layout: &Layout<'_>, id: ElementId) -> Vec<LayoutChild> {
        layout
            .layout_children(id)
            .into_iter()
            .map(LayoutChild::new)
            .collect()
    }
}

impl ElementKind for SectionElement {
    fn name(&self) -> &'static str {
        "Section"
    }

    fn is_container(&self) -> bool {
        true
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        out.badges.stack = true;
        out.property(
            "axis",
            if self.axis == Axis::Vertical {
                "vertical"
            } else {
                "horizontal"
            },
        );
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let children = Self::layout_children(layout, id);

        stack_size(layout, self.axis, self.spacing, proposal, &children)
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        let children = Self::layout_children(layout, id);

        stack_place(
            layout,
            self.axis,
            self.spacing,
            self.cross_fraction(),
            bounds,
            proposal,
            &children,
        );
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        for child in layout.paint_order(id) {
            layout.paint(child, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let mut ordered: Vec<(f32, ElementId)> = layout
            .children_seen(id, false)
            .into_iter()
            .map(|child| (layout.z_index(child), child))
            .collect();

        ordered.sort_by(|a, b| a.0.total_cmp(&b.0));

        ordered
            .into_iter()
            .rev()
            .any(|(_, child)| layout.hit_test(child, point, path))
    }
}

impl Section {
    /// The views of the section, in order.
    fn views(&self) -> impl Iterator<Item = &View> {
        self.header.iter().chain(&self.content).chain(&self.footer)
    }
}

impl ViewNode for Section {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let child_context = context.with_spacer_axis(Some(self.axis));
        let id = context.tree().insert(SectionElement {
            axis: self.axis,
            spacing: self.spacing,
            alignment: self.alignment,
        });

        crate::view::update::watch_owned_children(context, id);

        for view in self.views() {
            let element = view.lower_owned(&child_context);

            context.tree().attach(id, element);
        }

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Section>()) else {
            return false;
        };
        let children = context.tree().children(id);

        if self.axis != old.axis
            || self.header.is_some() != old.header.is_some()
            || self.footer.is_some() != old.footer.is_some()
            || self.content.len() != old.content.len()
            || children.len() != self.views().count()
        {
            return false;
        }

        context
            .tree()
            .update_kind::<SectionElement>(id, |element: &mut SectionElement| {
                let is_same = element.spacing.map(f32::to_bits) == self.spacing.map(f32::to_bits)
                    && element.alignment == self.alignment;

                element.spacing = self.spacing;
                element.alignment = self.alignment;

                if is_same {
                    Change::None
                } else {
                    Change::Layout
                }
            });

        let child_context = context.with_spacer_axis(Some(self.axis));

        for ((view, old), child) in self.views().zip(old.views()).zip(children) {
            view.update_child(old, id, child, &child_context);
        }

        true
    }
}
