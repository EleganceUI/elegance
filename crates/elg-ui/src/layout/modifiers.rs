//! Modifiers that take part in layout: they wrap one view and decide what it is offered, what size
//! the whole has, and where the view goes.

use crate::environment::prop::{IntoProp, Number, Prop};
use crate::ext::ModifierFn;
use crate::graphics::paint::DisplayList;
use crate::layout::frame::room_on;
use crate::layout::reads::{Reads, insert_reading};
use crate::layout::{Layout, aligned_position, aligned_position_in};
use crate::scroll::{ScrollInfo, ScrollInfoKey};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::update::update_only_child;
use crate::view::{LowerContext, View, ViewNode};
use elg_core::{AppCode, run_app_code, throw_usage};
use elg_geometry::{Alignment, Axis, EdgeInsets, Point, ProposedSize, Rect, Size};
use elg_reactive::{Binding, untrack};
use std::rc::Rc;

/// Which axes a responsive layout modifier or container constrains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutAxes {
    /// Horizontal axis only.
    Horizontal,
    /// Vertical axis only.
    Vertical,
    /// Both horizontal and vertical axes.
    #[default]
    Both,
}

impl LayoutAxes {
    pub const fn contains_horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }

    pub const fn contains_vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }
}

impl From<Axis> for LayoutAxes {
    fn from(axis: Axis) -> Self {
        match axis {
            Axis::Horizontal => Self::Horizontal,
            Axis::Vertical => Self::Vertical,
        }
    }
}

/// The view a modifier wraps, as the modifier sees it. It names an element of the pass it was
/// given in, and is for use there: it is not to be kept.
#[derive(Debug, Clone, Copy)]
pub struct LayoutChild(ElementId);

impl LayoutChild {
    pub(crate) fn new(element: ElementId) -> Self {
        Self(element)
    }

    pub(crate) fn element(&self) -> ElementId {
        self.0
    }

    /// How much room a stack gives the view before others: higher first.
    pub fn layout_priority(&self, layout: &mut Layout<'_>) -> f32 {
        layout.layout_priority(self.0)
    }

    /// Whether the view is flexible space.
    pub fn is_spacer(&self, layout: &mut Layout<'_>) -> bool {
        layout.is_spacer(self.0)
    }

    /// What a grid reads of the view.
    pub(crate) fn grid_cell(&self, layout: &mut Layout<'_>) -> crate::stacks::grid_view::GridCell {
        layout.grid_cell(self.0)
    }

    /// The size the view takes for `proposal`.
    pub fn size_that_fits(&self, layout: &mut Layout<'_>, proposal: ProposedSize) -> Size {
        layout.size_that_fits(self.0, proposal)
    }

    /// Puts the view at `position`, offered `proposal`.
    pub fn place(&self, layout: &mut Layout<'_>, position: Point, proposal: ProposedSize) {
        layout.place(self.0, position, proposal);
    }

    /// Distance from this child's top edge to its first (`last == false`) or last (`last == true`)
    /// text baseline for `proposal`, or `None` when it has no text baseline.
    pub fn text_baseline(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        last: bool,
    ) -> Option<f32> {
        layout.text_baseline(self.0, proposal, last)
    }
}

/// Takes part in layout, wrapping one view (padding, frame, ...).
///
/// What a modifier answers is kept for each proposal until the layout of the view or of something
/// inside it is invalidated, or until any state that the modifier read changes. So it must depend on
/// nothing but the proposal, state, and what it asks of its content.
pub trait LayoutModifier: 'static {
    /// The name that a tool that shows the tree gives the view of this modifier: that of its type,
    /// without its path and the word "Modifier" it ends with.
    fn inspect_name(&self) -> String {
        let full = std::any::type_name::<Self>();
        let short = full.rsplit("::").next().unwrap_or(full);

        short.strip_suffix("Modifier").unwrap_or(short).to_owned()
    }

    /// Reports modifier-specific properties and metrics for the inspector.
    fn inspect(&self, _out: &mut crate::accessibility::inspect::Inspection) {}

    /// Whether this modifier lays out as `other`, a modifier of any kind, does: what keeps the elements of a view
    /// that it modifies (`ViewNode::same_as`). False unless it is known.
    fn same_as(&self, _other: &dyn std::any::Any) -> bool {
        false
    }

    /// The size of the modified view for `proposal`, usually from measuring `content`.
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size;

    /// Places `content` within `bounds`, which has the size this modifier reported for `proposal`.
    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        content: LayoutChild,
    );

    /// A priority of its own for the modified view, which otherwise has its content's.
    fn layout_priority(&self) -> Option<f32> {
        None
    }

    /// The size that the modified view keeps as a pane of a split view, which otherwise is its content's.
    fn pane_size(&self) -> Option<crate::PaneSize> {
        None
    }

    /// Whether the modified view shows as a pane of a split view, which otherwise is its content's.
    fn pane_visible(&self) -> Option<Binding<bool>> {
        None
    }

    /// What a grid reads of the view that it adds to what its content has.
    fn grid_cell(&self) -> Option<crate::stacks::grid_view::GridCell> {
        None
    }

    /// Distance from this modified view's top edge to its first (`last == false`) or last
    /// (`last == true`) text baseline for `proposal`, or `None` when it has none.
    fn text_baseline(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
        last: bool,
    ) -> Option<f32> {
        content.text_baseline(layout, proposal, last)
    }
}

/// Hosts a modifier. A modifier that panics is reported once, and the view has no size and its
/// content is not placed until the layout of it or of something inside it is invalidated.
struct LayoutModifierElement {
    modifier: Rc<dyn LayoutModifier>,
    /// What the modifier reads: the view is laid out again when that changes.
    reads: Reads,
    failed: bool,
}

impl LayoutModifierElement {
    fn content(layout: &Layout<'_>, element: ElementId) -> Option<LayoutChild> {
        layout.children(element).first().copied().map(LayoutChild)
    }
}

impl ElementKind for LayoutModifierElement {
    fn name(&self) -> &'static str {
        "LayoutModifier"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        out.name = self.modifier.inspect_name();
        self.modifier.inspect(out);
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let Some(content) = Self::content(layout, id) else {
            return Size::default();
        };

        if self.failed {
            return Size::default();
        }

        let mut size = Size::default();

        self.failed = !run_app_code(AppCode::Layout, || {
            size = self
                .reads
                .read(|| self.modifier.size_that_fits(layout, proposal, content));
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
        let Some(content) = Self::content(layout, id) else {
            return;
        };

        if self.failed {
            return;
        }

        self.failed = !run_app_code(AppCode::Layout, || {
            self.reads
                .read(|| self.modifier.place(layout, bounds, proposal, content));
        });
    }

    fn layout_invalidated(&mut self) {
        self.failed = false;
        self.reads.begin_anew();
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        proposal: ProposedSize,
        last: bool,
    ) -> Option<f32> {
        let content = Self::content(layout, id)?;
        if self.failed {
            return None;
        }

        let mut baseline = None;

        self.failed = !run_app_code(AppCode::Layout, || {
            baseline = self
                .reads
                .read(|| self.modifier.text_baseline(layout, proposal, content, last));
        });

        if self.failed { None } else { baseline }
    }

    fn pane_size(&mut self, layout: &mut Layout<'_>, id: ElementId) -> Option<crate::PaneSize> {
        let mut own = None;

        // Its answer is app code: a panic is reported and counts as none.
        run_app_code(AppCode::Layout, || {
            own = self.reads.read(|| self.modifier.pane_size());
        });

        own.or_else(|| {
            Self::content(layout, id).and_then(|content| layout.pane_size(content.element()))
        })
    }

    fn pane_visible(&mut self, layout: &mut Layout<'_>, id: ElementId) -> Option<Binding<bool>> {
        let mut own = None;

        // Its answer is app code: a panic is reported and counts as none.
        run_app_code(AppCode::Layout, || {
            own = self.reads.read(|| self.modifier.pane_visible());
        });

        own.or_else(|| {
            Self::content(layout, id).and_then(|content| layout.pane_visible(content.element()))
        })
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        let mut own = None;

        // Its answer is app code: a panic is reported and counts as none.
        run_app_code(AppCode::Layout, || {
            own = self.reads.read(|| self.modifier.layout_priority());
        });

        match own {
            Some(priority) => priority,
            None => {
                Self::content(layout, id).map_or(0.0, |content| content.layout_priority(layout))
            }
        }
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::content(layout, id).is_some_and(|content| content.is_spacer(layout))
    }

    fn grid_cell(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> crate::stacks::grid_view::GridCell {
        let mut own = None;

        // Its answer is app code: a panic is reported and counts as none.
        run_app_code(AppCode::Layout, || {
            own = self.reads.read(|| self.modifier.grid_cell());
        });

        let inner = Self::content(layout, id)
            .map_or_else(Default::default, |content| content.grid_cell(layout));

        own.unwrap_or_default().over(inner)
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        layout
            .children(id)
            .first()
            .map_or(0.0, |&content| layout.z_index(content))
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if self.failed {
            return;
        }

        if let Some(&content) = layout.children(id).first() {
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
        if self.failed {
            return false;
        }

        match layout.children(id).first() {
            Some(&content) => layout.hit_test(content, point, path),
            None => false,
        }
    }
}

struct Modified {
    content: View,
    modifier: Rc<dyn LayoutModifier>,
    /// The modifier as `Any`, for the `same_as` of a modifier of its kind.
    any: Rc<dyn std::any::Any>,
}

impl Modified {
    fn new(content: View, modifier: Rc<impl LayoutModifier>) -> Self {
        Self {
            content,
            modifier: modifier.clone(),
            any: modifier,
        }
    }
}

impl ViewNode for Modified {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<Modified>())
            .is_some_and(|other| {
                self.modifier.same_as(other.any.as_ref()) && self.content.same_as(&other.content)
            })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    /// Takes the new modifier, of whatever kind, and updates the content.
    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Modified>()) else {
            return false;
        };

        if !self.modifier.same_as(old.any.as_ref()) {
            let modifier = self.modifier.clone();

            context
                .tree()
                .update_kind::<LayoutModifierElement>(id, |element| {
                    element.modifier = modifier;
                    element.failed = false;

                    Change::Layout
                });
        }

        update_only_child(&self.content, &old.content, id, context)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = insert_reading(context, |reads| LayoutModifierElement {
            modifier: self.modifier.clone(),
            reads,
            failed: false,
        });

        crate::view::update::watch_owned_children(context, id);

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        id
    }
}

/// The proposal with `insets` taken off, never below 0; a side that is not proposed stays so.
fn sanitize_insets(insets: EdgeInsets) -> EdgeInsets {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };

    EdgeInsets {
        top: finite(insets.top),
        leading: finite(insets.leading),
        bottom: finite(insets.bottom),
        trailing: finite(insets.trailing),
    }
}

fn inset(proposal: ProposedSize, insets: EdgeInsets) -> ProposedSize {
    let insets = sanitize_insets(insets);
    let shrink = |length: Option<f32>, amount: f32| {
        length.map(|length| {
            if length.is_nan() {
                0.0
            } else {
                (length - amount).max(0.0)
            }
        })
    };

    ProposedSize {
        width: shrink(proposal.width, insets.leading + insets.trailing),
        height: shrink(proposal.height, insets.top + insets.bottom),
    }
}

/// Space around the content: it is offered the proposal less the insets, and the view is its size
/// plus the insets. The insets can change.
struct PaddingElement {
    insets: EdgeInsets,
}

impl ElementKind for PaddingElement {
    fn name(&self) -> &'static str {
        "Padding"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        let insets = self.insets;

        out.metrics.padding = Some(insets);
        out.property(
            "insets",
            format!(
                "top {:.0}, leading {:.0}, bottom {:.0}, trailing {:.0}",
                insets.top, insets.leading, insets.bottom, insets.trailing
            ),
        );
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let Some(&content) = layout.children(id).first() else {
            return Size::new(
                self.insets.leading + self.insets.trailing,
                self.insets.top + self.insets.bottom,
            );
        };

        let size = layout.size_that_fits(content, inset(proposal, self.insets));

        Size::new(
            size.width + self.insets.leading + self.insets.trailing,
            size.height + self.insets.top + self.insets.bottom,
        )
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        proposal: ProposedSize,
        last: bool,
    ) -> Option<f32> {
        let content = layout.children(id).first().copied()?;

        layout
            .text_baseline(content, inset(proposal, self.insets), last)
            .map(|y| y + self.insets.top)
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(&content) = layout.children(id).first() {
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
        match layout.children(id).first() {
            Some(&content) => layout.hit_test(content, point, path),
            None => false,
        }
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(&content) = layout.children(id).first() {
            let left = self.insets.left(layout.layout_direction());
            let position = Point::new(bounds.x + left, bounds.y + self.insets.top);

            layout.place(content, position, inset(proposal, self.insets));
        }
    }
}

pub(crate) struct Padded {
    pub(crate) content: View,
    pub(crate) insets: Prop<EdgeInsets>,
}

impl ViewNode for Padded {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<Padded>())
            .is_some_and(|other| {
                self.insets == other.insets && self.content.same_as(&other.content)
            })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        old.as_any()
            .and_then(|old| old.downcast_ref::<Padded>())
            .is_some_and(|old| {
                context.rebind::<PaddingElement, EdgeInsets>(id, "insets", self.insets.clone())
                    && update_only_child(&self.content, &old.content, id, context)
            })
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(PaddingElement {
            insets: EdgeInsets::default(),
        });

        context.bind_as(
            id,
            "insets",
            self.insets.clone(),
            |padding: &mut PaddingElement, insets| {
                let insets = sanitize_insets(insets);

                if padding.insets == insets {
                    return Change::None;
                }

                padding.insets = insets;

                Change::Layout
            },
        );

        crate::view::update::watch_owned_children(context, id);

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        id
    }
}

/// Options for dividing a container (or scroll viewport) along axes into equal columns or rows:
/// `.container_relative_frame(.horizontal, count: 3, span: 1, spacing: 12)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContainerRelativeFrameOptions {
    /// Total equal divisions across the container (at least 1).
    pub count: u32,
    /// Number of divisions this view spans (at least 1).
    pub span: u32,
    /// Gap between adjacent divisions, in points.
    pub spacing: f32,
    /// Alignment of the content inside the computed frame.
    pub alignment: Alignment,
}

impl Default for ContainerRelativeFrameOptions {
    fn default() -> Self {
        Self {
            count: 1,
            span: 1,
            spacing: 0.0,
            alignment: Alignment::CENTER,
        }
    }
}

#[crate::dot_helpers]
impl ContainerRelativeFrameOptions {
    pub fn count(mut self, count: u32) -> Self {
        self.count = count;

        self
    }

    pub fn span(mut self, span: u32) -> Self {
        self.span = span;

        self
    }

    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.spacing = spacing.to_f32();

        self
    }

    pub fn alignment(mut self, alignment: impl Into<Alignment>) -> Self {
        self.alignment = alignment.into();

        self
    }
}

fn divided_axis_length(
    proposed: Option<f32>,
    options: ContainerRelativeFrameOptions,
    scroll_info: Option<&Rc<dyn ScrollInfo>>,
    axis: Axis,
) -> Option<f32> {
    let base = room_on(axis, proposed, scroll_info)?;

    if base.is_infinite() {
        return Some(f32::INFINITY);
    }

    let count = options.count.max(1) as f32;
    let span = options.span.max(1) as f32;
    let spacing = if options.spacing.is_finite() {
        options.spacing.max(0.0)
    } else {
        0.0
    };
    let gaps = (count - 1.0) * spacing;
    let unit = ((base - gaps) / count).max(0.0);

    Some((unit * span + (span - 1.0) * spacing).max(0.0))
}

struct RelativeFrameElement {
    axes: LayoutAxes,
    options: ContainerRelativeFrameOptions,
    scroll_info: Option<Rc<dyn ScrollInfo>>,
    watched_id: Option<ElementId>,
}

impl Drop for RelativeFrameElement {
    fn drop(&mut self) {
        if let (Some(info), Some(id)) = (&self.scroll_info, self.watched_id) {
            info.unwatch(id);
        }
    }
}

impl RelativeFrameElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<LayoutChild> {
        layout.children(id).first().copied().map(LayoutChild)
    }

    fn resolved_dims(&self, proposal: ProposedSize) -> (Option<f32>, Option<f32>) {
        let info = self.scroll_info.as_ref();

        (
            self.axes
                .contains_horizontal()
                .then(|| divided_axis_length(proposal.width, self.options, info, Axis::Horizontal))
                .flatten(),
            self.axes
                .contains_vertical()
                .then(|| divided_axis_length(proposal.height, self.options, info, Axis::Vertical))
                .flatten(),
        )
    }

    fn content_proposal(&self, proposal: ProposedSize) -> ProposedSize {
        let (width, height) = self.resolved_dims(proposal);

        ProposedSize {
            width: width.or(proposal.width),
            height: height.or(proposal.height),
        }
    }
}

impl ElementKind for RelativeFrameElement {
    fn name(&self) -> &'static str {
        "ContainerRelativeFrame"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        out.property("axes", format!("{:?}", self.axes));
        out.property("count", self.options.count);
        out.property("span", self.options.span);
        out.property("spacing", format!("{:.0}", self.options.spacing));
        out.property("alignment", format!("{:?}", self.options.alignment));
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let Some(content) = Self::content(layout, id) else {
            return Size::default();
        };
        let (width, height) = self.resolved_dims(proposal);
        let offer = ProposedSize {
            width: width.or(proposal.width),
            height: height.or(proposal.height),
        };
        let size = content.size_that_fits(layout, offer);

        Size::new(width.unwrap_or(size.width), height.unwrap_or(size.height))
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = Self::content(layout, id) {
            let offer = self.content_proposal(proposal);
            let size = content.size_that_fits(layout, offer);
            let direction = layout.layout_direction();

            content.place(
                layout,
                aligned_position_in(bounds, size, self.options.alignment, direction),
                offer,
            );
        }
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        proposal: ProposedSize,
        last: bool,
    ) -> Option<f32> {
        let content = Self::content(layout, id)?;
        let (width, height) = self.resolved_dims(proposal);
        let offer = ProposedSize {
            width: width.or(proposal.width),
            height: height.or(proposal.height),
        };
        let child_size = content.size_that_fits(layout, offer);
        let own_size = Size::new(
            width.unwrap_or(child_size.width),
            height.unwrap_or(child_size.height),
        );
        let pos = aligned_position(
            Rect::new(0.0, 0.0, own_size.width, own_size.height),
            child_size,
            self.options.alignment,
        );

        content
            .text_baseline(layout, offer, last)
            .map(|y| pos.y + y)
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| content.layout_priority(layout))
    }

    fn pane_size(&mut self, layout: &mut Layout<'_>, id: ElementId) -> Option<crate::PaneSize> {
        Self::content(layout, id).and_then(|content| layout.pane_size(content.element()))
    }

    fn pane_visible(&mut self, layout: &mut Layout<'_>, id: ElementId) -> Option<Binding<bool>> {
        Self::content(layout, id).and_then(|content| layout.pane_visible(content.element()))
    }

    fn grid_cell(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> crate::stacks::grid_view::GridCell {
        Self::content(layout, id).map_or_else(Default::default, |content| content.grid_cell(layout))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::content(layout, id).is_some_and(|content| content.is_spacer(layout))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        layout
            .children(id)
            .first()
            .map_or(0.0, |&content| layout.z_index(content))
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(&content) = layout.children(id).first() {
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
        layout
            .children(id)
            .first()
            .is_some_and(|&content| layout.hit_test(content, point, path))
    }
}

pub(crate) struct ContainerRelativeFramed {
    pub(crate) content: View,
    pub(crate) axes: LayoutAxes,
    pub(crate) options: ContainerRelativeFrameOptions,
}

impl ViewNode for ContainerRelativeFramed {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<ContainerRelativeFramed>())
            .is_some_and(|other| {
                self.axes == other.axes
                    && self.options == other.options
                    && self.content.same_as(&other.content)
            })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let scroll_info = untrack(|| context.environment().get::<ScrollInfoKey>());
        let id = context.tree().insert(RelativeFrameElement {
            axes: self.axes,
            options: self.options,
            scroll_info: scroll_info.clone(),
            watched_id: None,
        });

        if let Some(info) = &scroll_info {
            info.watch(id);
            context
                .tree()
                .with_kind_mut(id, |element: &mut RelativeFrameElement| {
                    element.watched_id = Some(id);
                });
        }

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
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<ContainerRelativeFramed>())
        else {
            return false;
        };

        if self.axes != old.axes || self.options != old.options {
            let axes = self.axes;
            let options = self.options;

            if context
                .tree()
                .update_kind::<RelativeFrameElement>(id, |element| {
                    element.axes = axes;
                    element.options = options;

                    Change::Layout
                })
                .is_none()
            {
                return false;
            }
        }

        update_only_child(&self.content, &old.content, id, context)
    }
}

/// How the padding of a view is made of its sides, for `.padding(top: 8, horizontal: 12)`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PaddingOptions {
    pub insets: EdgeInsets,
}

#[crate::dot_helpers]
impl PaddingOptions {
    pub fn top(mut self, length: impl Number) -> Self {
        self.insets.top = length.to_f32();

        self
    }

    pub fn leading(mut self, length: impl Number) -> Self {
        self.insets.leading = length.to_f32();

        self
    }

    pub fn bottom(mut self, length: impl Number) -> Self {
        self.insets.bottom = length.to_f32();

        self
    }

    pub fn trailing(mut self, length: impl Number) -> Self {
        self.insets.trailing = length.to_f32();

        self
    }

    /// Leading and trailing.
    pub fn horizontal(mut self, length: impl Number) -> Self {
        let length = length.to_f32();

        self.insets.leading = length;
        self.insets.trailing = length;

        self
    }

    /// Top and bottom.
    pub fn vertical(mut self, length: impl Number) -> Self {
        let length = length.to_f32();

        self.insets.top = length;
        self.insets.bottom = length;

        self
    }

    /// Every side.
    pub fn all(mut self, length: impl Number) -> Self {
        self.insets = EdgeInsets::all(length.to_f32());

        self
    }
}

/// An aspect ratio and what fills the space with it: with no ratio, that of the view's ideal size.
#[derive(Debug, Clone, PartialEq)]
pub struct AspectRatioOptions {
    pub ratio: Option<Prop<f32>>,
    pub mode: ContentMode,
}

impl Default for AspectRatioOptions {
    fn default() -> Self {
        Self {
            ratio: None,
            mode: ContentMode::Fit,
        }
    }
}

#[crate::dot_helpers]
impl AspectRatioOptions {
    /// Width divided by height.
    pub fn ratio(mut self, ratio: impl IntoProp<f32>) -> Self {
        self.ratio = Some(ratio.into_prop());

        self
    }

    pub fn mode(mut self, mode: impl Into<ContentMode>) -> Self {
        self.mode = mode.into();

        self
    }
}

/// Whether content at an aspect ratio fits inside what it is offered or covers it, which is also
/// how pictures and video are drawn in their frames: one type for both.
pub use elg_render::display::ContentMode;

/// Offers the content a size at an aspect ratio.
#[derive(PartialEq)]
struct AspectRatioModifier {
    /// Width divided by height; unset: that of the content's ideal size. Needs no environment.
    ratio: Option<Prop<f32>>,
    mode: ContentMode,
}

impl AspectRatioModifier {
    fn content_proposal(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> ProposedSize {
        let mut ratio = self
            .ratio
            .as_ref()
            .and_then(Prop::try_get)
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or(0.0);

        if ratio <= 0.0 {
            let ideal = content.size_that_fits(layout, ProposedSize::unspecified());

            if !(ideal.width > 0.0
                && ideal.height > 0.0
                && ideal.width.is_finite()
                && ideal.height.is_finite())
            {
                // No shape to keep.
                return proposal;
            }

            ratio = ideal.width / ideal.height;
        }

        if !ratio.is_finite() || ratio <= 0.0 {
            return proposal;
        }

        let finite = |length: Option<f32>| length.filter(|length| length.is_finite());

        match (finite(proposal.width), finite(proposal.height)) {
            (Some(width), Some(height)) => {
                let width = match self.mode {
                    ContentMode::Fit => width.min(height * ratio),
                    ContentMode::Fill => width.max(height * ratio),
                };

                ProposedSize {
                    width: Some(width),
                    height: Some(width / ratio),
                }
            }
            (Some(width), None) => ProposedSize {
                width: Some(width),
                height: Some(width / ratio),
            },
            (None, Some(height)) => ProposedSize {
                width: Some(height * ratio),
                height: Some(height),
            },
            (None, None) => {
                // Nothing to fit into: the content's ideal width, at the ratio.
                let ideal = content.size_that_fits(layout, ProposedSize::unspecified());

                ProposedSize {
                    width: Some(ideal.width),
                    height: Some(ideal.width / ratio),
                }
            }
        }
    }
}

impl LayoutModifier for AspectRatioModifier {
    fn same_as(&self, other: &dyn std::any::Any) -> bool {
        crate::view::same_value(self, other)
    }

    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size {
        let offer = self.content_proposal(layout, proposal, content);

        content.size_that_fits(layout, offer)
    }

    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        content: LayoutChild,
    ) {
        let offer = self.content_proposal(layout, proposal, content);

        content.place(layout, Point::new(bounds.x, bounds.y), offer);
    }

    fn text_baseline(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
        last: bool,
    ) -> Option<f32> {
        let offer = self.content_proposal(layout, proposal, content);

        content.text_baseline(layout, offer, last)
    }
}

/// Gives the view a layout priority, and lays it out as it is.
#[derive(PartialEq)]
pub(crate) struct LayoutPriorityModifier {
    pub(crate) priority: f32,
}

impl LayoutModifier for LayoutPriorityModifier {
    fn same_as(&self, other: &dyn std::any::Any) -> bool {
        crate::view::same_value(self, other)
    }

    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size {
        content.size_that_fits(layout, proposal)
    }

    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        content: LayoutChild,
    ) {
        content.place(layout, Point::new(bounds.x, bounds.y), proposal);
    }

    fn layout_priority(&self) -> Option<f32> {
        Some(self.priority)
    }
}

/// `view` at `ratio`, or at the ratio of its ideal size without one.
pub(crate) fn sized_by_ratio(ratio: Option<Prop<f32>>, mode: ContentMode) -> impl ModifierFn {
    if let Some(Prop::Value(ratio)) = ratio
        && !(ratio > 0.0 && ratio.is_finite())
    {
        throw_usage(format!("aspect_ratio({ratio}): the ratio must be positive"));
    }

    move |content| {
        View::new(SizedByRatio {
            content,
            ratio,
            mode,
        })
    }
}

/// The modifier that lays a view out with `modifier`.
pub(crate) fn layout_modified(modifier: impl LayoutModifier) -> impl ModifierFn {
    let modifier = Rc::new(modifier);

    move |content| View::new(Modified::new(content, modifier))
}

/// A view at an aspect ratio, which may need the environment that it is lowered in.
struct SizedByRatio {
    content: View,
    ratio: Option<Prop<f32>>,
    mode: ContentMode,
}

impl SizedByRatio {
    fn modified(&self, context: &LowerContext) -> Modified {
        let ratio = self.ratio.as_ref();
        let modifier = AspectRatioModifier {
            ratio: ratio.map(|ratio| ratio.resolved_in(context.environment())),
            mode: self.mode,
        };

        Modified::new(self.content.clone(), Rc::new(modifier))
    }
}

impl ViewNode for SizedByRatio {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<Self>())
            .is_some_and(|other| {
                self.ratio == other.ratio
                    && self.mode == other.mode
                    && self.content.same_as(&other.content)
            })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        self.modified(context).lower(context)
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> bool {
        old.as_any()
            .and_then(|old| old.downcast_ref::<Self>())
            .is_some_and(|old| {
                self.modified(context)
                    .update(&old.modified(context), id, depth, context)
            })
    }
}
