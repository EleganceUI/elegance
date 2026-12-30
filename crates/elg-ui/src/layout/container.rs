//! Layouts that arrange any number of children.

use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::layout::modifiers::LayoutChild;
use crate::layout::reads::{Reads, insert_reading};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{LowerContext, View, ViewNode};
use elg_core::{AppCode, run_app_code};
use elg_geometry::{Axis, Point, ProposedSize, Rect, Size};
use elg_reactive::untrack;
use std::any::Any;
use std::rc::Rc;

/// Arranges the children of a view: what size they take together, and where each goes.
///
/// What a layout answers is kept for each proposal until the layout of the view or of something
/// inside it is invalidated, or until any state that the layout read changes. So it must depend on
/// nothing but the proposal, state, and what it asks of its children.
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

    /// Distance from this container's top edge to its first (`last == false`) or last
    /// (`last == true`) text baseline when laid out with `proposal`, or `None` when none applies.
    fn text_baseline(
        &self,
        _layout: &mut Layout<'_>,
        _proposal: ProposedSize,
        _children: &[LayoutChild],
        _last: bool,
    ) -> Option<f32> {
        None
    }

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

    /// Reports layout-specific properties, badges, and container guides for the inspector.
    fn inspect(&self, _out: &mut crate::accessibility::inspect::Inspection) {}

    /// Whether the cells of a list among the children are the rows that a selection is of. Only
    /// stacks have rows: the cells of a grid, or of a layout of your own, are not rows, and are not
    /// given the look of one.
    fn has_rows(&self) -> bool {
        false
    }

    /// Whether this layout lays out as `other`, a layout of any kind, does: what keeps the elements of a view that
    /// is laid out by it (`ViewNode::same_as`). False unless it is known.
    fn same_as(&self, _other: &dyn Any) -> bool {
        false
    }

    /// A view that arranges `children` with this layout.
    fn view(self, children: Vec<View>) -> View
    where
        Self: Sized,
    {
        container(self, children)
    }
}

/// What a [`ContainerElement`] asks of a layout: a plain one, or one with a cache of its own.
trait Host {
    fn size_that_fits(
        &mut self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size;

    fn place_children(
        &mut self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        children: &[LayoutChild],
    );

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
        last: bool,
    ) -> Option<f32>;

    /// The layout of the view, or of something inside it, was invalidated.
    fn invalidated(&mut self);

    fn inspect_name(&self) -> String;

    fn inspect(&self, _out: &mut crate::accessibility::inspect::Inspection) {}
}

/// Makes the hosts of a layout, one for each element it is lowered into (a view can be lowered more
/// than once, and each element has its own cache), and says what lowering needs of the layout.
trait HostFactory {
    /// A host for an element that is lowered in `environment`.
    fn host(&self, environment: &EnvironmentValues) -> Box<dyn Host>;

    fn spacer_axis(&self) -> Option<Axis>;

    fn has_rows(&self) -> bool;

    /// The layout, for the `same_as` of a layout of its kind.
    fn layout(&self) -> &dyn Any;

    /// Whether the layout lays out as that of `other` does.
    fn same_as(&self, other: &dyn HostFactory) -> bool;
}

/// A layout, and the same as `Any`.
struct PlainFactory(Rc<dyn ContainerLayout>, Rc<dyn Any>);

struct PlainHost(Rc<dyn ContainerLayout>);

impl Host for PlainHost {
    fn size_that_fits(
        &mut self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        self.0.size_that_fits(layout, proposal, children)
    }

    fn place_children(
        &mut self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) {
        self.0.place_children(layout, bounds, proposal, children);
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
        last: bool,
    ) -> Option<f32> {
        self.0.text_baseline(layout, proposal, children, last)
    }

    fn invalidated(&mut self) {}

    fn inspect_name(&self) -> String {
        self.0.inspect_name()
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        self.0.inspect(out);
    }
}

impl HostFactory for PlainFactory {
    fn host(&self, _: &EnvironmentValues) -> Box<dyn Host> {
        Box::new(PlainHost(self.0.clone()))
    }

    fn layout(&self) -> &dyn Any {
        self.1.as_ref()
    }

    fn same_as(&self, other: &dyn HostFactory) -> bool {
        self.0.same_as(other.layout())
    }

    fn spacer_axis(&self) -> Option<Axis> {
        self.0.spacer_axis()
    }

    fn has_rows(&self) -> bool {
        self.0.has_rows()
    }
}

/// Hosts a layout. A layout that panics is reported once, and the view then has no size and its
/// children are not placed, until the layout of it or of something inside it is invalidated.
struct ContainerElement {
    host: Box<dyn Host>,
    /// What the layout reads: the view is laid out again when that changes.
    reads: Reads,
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

    fn is_container(&self) -> bool {
        true
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        out.name = self.host.inspect_name();
        self.host.inspect(out);
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        if self.failed {
            return Size::default();
        }

        let children = children_of(layout, id);
        let mut size = Size::default();

        self.failed = !run_app_code(AppCode::Layout, || {
            size = self
                .reads
                .read(|| self.host.size_that_fits(layout, proposal, &children));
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
            self.reads.read(|| {
                self.host
                    .place_children(layout, bounds, proposal, &children);
            });
        });
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        proposal: ProposedSize,
        last: bool,
    ) -> Option<f32> {
        if self.failed {
            return None;
        }

        let children = children_of(layout, id);
        let mut baseline = None;

        self.failed = !run_app_code(AppCode::Layout, || {
            baseline = self
                .reads
                .read(|| self.host.text_baseline(layout, proposal, &children, last));
        });

        if self.failed { None } else { baseline }
    }

    fn layout_invalidated(&mut self) {
        self.failed = false;
        self.reads.begin_anew();
        self.host.invalidated();
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        // A layout that failed shows nothing this frame.
        if self.failed {
            return;
        }

        let begin = list.mark();
        let order = layout.paint_order(id);
        let is_raised = |layout: &mut Layout<'_>, child: ElementId| layout.z_index(child) > 0.0;
        // What is in front is at the end.
        let first_raised = match order.last() {
            Some(&last) if is_raised(layout, last) => {
                order.partition_point(|child| !is_raised(layout, *child))
            }
            _ => order.len(),
        };
        let mut raised = None;

        for (index, child) in order.into_iter().enumerate() {
            let before = list.mark();

            if index == first_raised {
                raised = Some(list.commands.len());
            }

            layout.paint(child, list);
            list.draw_rings_behind(begin, before);
        }

        list.raised = raised;
    }

    /// Front to back, which is the reverse of drawing.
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
    layout: Rc<dyn HostFactory>,
    children: Vec<View>,
}

impl ViewNode for Container {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        let Some(other) = other
            .as_any()
            .and_then(|other| other.downcast_ref::<Container>())
        else {
            return false;
        };

        self.layout.same_as(other.layout.as_ref())
            && self.children.len() == other.children.len()
            && self
                .children
                .iter()
                .zip(&other.children)
                .all(|(child, other)| child.same_as(other))
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = insert_reading(context, |reads| ContainerElement {
            host: self.layout.host(context.environment()),
            reads,
            failed: false,
        });
        let contexts = self.child_contexts(context);

        crate::view::update::watch_owned_children(context, id);

        for child in &self.children {
            let child = child.lower_owned(contexts.of(child));

            context.tree().attach(id, child);
        }

        id
    }

    /// Takes the new layout, which lays the children out from then on, and updates the children one by one.
    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Container>()) else {
            return false;
        };
        let elements = context.tree().children(id);

        // Each child made one element; where there are others (or fewer), which child made which is not known.
        if self.children.len() != old.children.len() || elements.len() != self.children.len() {
            return false;
        }

        if !self.layout.same_as(old.layout.as_ref()) {
            let host = self.layout.host(context.environment());

            context
                .tree()
                .update_kind::<ContainerElement>(id, |element| {
                    element.host = host;
                    element.failed = false;

                    Change::Layout
                });
        }

        let contexts = self.child_contexts(context);

        for ((child, old_child), element) in self.children.iter().zip(&old.children).zip(elements) {
            child.update_child(old_child, id, element, contexts.of(child));
        }

        true
    }
}

/// What the children of a container are lowered with.
struct ChildContexts {
    /// For a child that takes the selection of rows, if one does.
    inner: LowerContext,
    /// For the others.
    others: LowerContext,
    has_rows: bool,
    for_each: bool,
}

impl ChildContexts {
    fn of(&self, child: &View) -> &LowerContext {
        // A layout with no rows takes none of the selection into its children, and a stack with a list among them
        // takes it for the list only.
        if !self.has_rows || (self.for_each && !child.is_for_each()) {
            &self.others
        } else {
            &self.inner
        }
    }
}

impl Container {
    fn child_contexts(&self, context: &LowerContext) -> ChildContexts {
        // Spacers directly among the children grow along the layout's axis. The answer is app
        // code: a panic is reported and counts as no axis.
        let mut axis = None;

        run_app_code(AppCode::Layout, || axis = self.layout.spacer_axis());

        let inner = context.with_spacer_axis(axis);

        // Selectable rows are those of the ForEach children of a stack; the others are not rows,
        // and nothing inside them is to take the selection.
        let mut has_rows = false;

        run_app_code(AppCode::Layout, || has_rows = self.layout.has_rows());

        ChildContexts {
            for_each: has_rows && self.children.iter().any(View::is_for_each),
            others: inner.with_rows(None),
            inner,
            has_rows,
        }
    }
}

/// A view that arranges `children` with `layout`.
pub fn container(layout: impl ContainerLayout, children: Vec<View>) -> View {
    let layout = Rc::new(layout);

    View::new(Container {
        layout: Rc::new(PlainFactory(layout.clone(), layout)),
        children,
    })
}

/// A layout with a space between its children that can be given to it.
pub(crate) trait SpacedLayout: ContainerLayout + Copy {
    fn with_spacing(self, spacing: f32) -> Self;
}

/// A layout whose spacing can change: it is read as the children are laid out, which are laid out again as it changes.
#[derive(Default)]
pub(crate) struct Spaced<L> {
    pub(crate) layout: L,
    /// Unset, the spacing is what the layout says.
    spacing: Option<Prop<f32>>,
    /// The view between the children, if there is one.
    pub(crate) separators: Option<View>,
}

impl<L: SpacedLayout> Spaced<L> {
    pub(crate) fn set_spacing(&mut self, spacing: Prop<f32>) {
        self.spacing = Some(spacing);
    }

    /// A view that arranges `children` with this layout.
    pub(crate) fn view(self, children: Vec<View>) -> View {
        let layout = self.layout;

        match self.spacing {
            None => container(layout, children),
            Some(Prop::Value(spacing)) => container(layout.with_spacing(spacing), children),
            Some(spacing) => View::new(Container {
                layout: Rc::new(SpacedFactory { layout, spacing }),
                children,
            }),
        }
    }
}

struct SpacedFactory<L> {
    layout: L,
    spacing: Prop<f32>,
}

struct SpacedHost<L> {
    layout: L,
    /// Needs no environment any more.
    spacing: Prop<f32>,
}

impl<L: SpacedLayout> SpacedHost<L> {
    fn now(&self) -> L {
        match self.spacing.try_get() {
            Some(spacing) => self.layout.with_spacing(spacing),
            None => self.layout,
        }
    }
}

impl<L: SpacedLayout> Host for SpacedHost<L> {
    fn size_that_fits(
        &mut self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        self.now().size_that_fits(layout, proposal, children)
    }

    fn place_children(
        &mut self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) {
        self.now()
            .place_children(layout, bounds, proposal, children);
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
        last: bool,
    ) -> Option<f32> {
        self.now().text_baseline(layout, proposal, children, last)
    }

    fn invalidated(&mut self) {}

    fn inspect_name(&self) -> String {
        self.layout.inspect_name()
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        untrack(|| self.now()).inspect(out);
    }
}

impl<L: SpacedLayout> HostFactory for SpacedFactory<L> {
    fn host(&self, environment: &EnvironmentValues) -> Box<dyn Host> {
        Box::new(SpacedHost {
            layout: self.layout,
            spacing: self.spacing.resolved_in(environment),
        })
    }

    fn layout(&self) -> &dyn Any {
        self
    }

    fn same_as(&self, other: &dyn HostFactory) -> bool {
        other.layout().downcast_ref::<Self>().is_some_and(|other| {
            self.layout.same_as(&other.layout) && self.spacing == other.spacing
        })
    }

    fn spacer_axis(&self) -> Option<Axis> {
        self.layout.spacer_axis()
    }

    fn has_rows(&self) -> bool {
        self.layout.has_rows()
    }
}

/// A layout with a cache of its own: a value that it makes from its children once and keeps, so that
/// measuring and placing, and the passes after, need not work it out again.
///
/// Each view has one cache. It is made the first time the layout is asked for a size or to place the
/// children, and is brought up to date ([`update_cache`](Self::update_cache)) when the layout of the
/// view, or of something inside it, has been invalidated since: a child came, went or changed its
/// size, or state that the layout read changed. It is not refreshed when only the proposal changes,
/// so it must depend on nothing but the children and state.
pub trait CachedLayout: 'static {
    /// What the layout keeps.
    type Cache: 'static;

    /// Makes the cache from the children.
    fn make_cache(&self, layout: &mut Layout<'_>, children: &[LayoutChild]) -> Self::Cache;

    /// Brings the cache up to date with the children, which have changed. Makes it again unless the
    /// layout can do better.
    fn update_cache(
        &self,
        cache: &mut Self::Cache,
        layout: &mut Layout<'_>,
        children: &[LayoutChild],
    ) {
        *cache = self.make_cache(layout, children);
    }

    /// The size the layout takes for `proposal`. What it answers is kept for each proposal like
    /// that of a [`ContainerLayout`].
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
        cache: &mut Self::Cache,
    ) -> Size;

    /// Places every child with [`LayoutChild::place`]. `bounds` has the size reported for
    /// `proposal`.
    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        children: &[LayoutChild],
        cache: &mut Self::Cache,
    );

    /// Distance from this container's top edge to its first (`last == false`) or last
    /// (`last == true`) text baseline when laid out with `proposal`, or `None` when none applies.
    fn text_baseline(
        &self,
        _layout: &mut Layout<'_>,
        _proposal: ProposedSize,
        _children: &[LayoutChild],
        _cache: &mut Self::Cache,
        _last: bool,
    ) -> Option<f32> {
        None
    }

    /// The axis along which spacers among the children expand.
    fn spacer_axis(&self) -> Option<Axis> {
        None
    }

    /// The name that a tool that shows the tree gives the view of this layout.
    fn inspect_name(&self) -> String {
        let full = std::any::type_name::<Self>();
        let short = full.rsplit("::").next().unwrap_or(full);

        short.strip_suffix("Layout").unwrap_or(short).to_owned()
    }

    /// Reports layout-specific properties, badges, and container guides for the inspector.
    fn inspect(&self, _out: &mut crate::accessibility::inspect::Inspection) {}

    /// Whether the cells of a list among the children are rows (see
    /// [`ContainerLayout::has_rows`]).
    fn has_rows(&self) -> bool {
        false
    }

    /// Whether this layout lays out as `other`, a layout of any kind, does: what keeps the elements of a view that
    /// is laid out by it (`ViewNode::same_as`). False unless it is known.
    fn same_as(&self, _other: &dyn Any) -> bool {
        false
    }

    /// A view that arranges `children` with this layout.
    fn view(self, children: Vec<View>) -> View
    where
        Self: Sized,
    {
        cached_container(self, children)
    }
}

struct CachedFactory<L: CachedLayout>(Rc<L>);

/// The cache of one element. It is taken out while the layout works with it, so that a layout that
/// panics leaves none, and the next pass makes it again.
struct CachedHost<L: CachedLayout> {
    layout: Rc<L>,
    cache: Option<L::Cache>,
    stale: bool,
}

impl<L: CachedLayout> CachedHost<L> {
    /// The cache, made if there is none and brought up to date if the layout was invalidated.
    fn ready(&mut self, layout: &mut Layout<'_>, children: &[LayoutChild]) -> &mut L::Cache {
        let (mut cache, fresh) = match self.cache.take() {
            Some(cache) => (cache, false),
            None => (self.layout.make_cache(layout, children), true),
        };

        if self.stale && !fresh {
            self.layout.update_cache(&mut cache, layout, children);
        }

        self.stale = false;

        self.cache.insert(cache)
    }
}

impl<L: CachedLayout> Host for CachedHost<L> {
    fn size_that_fits(
        &mut self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        let layout_of = self.layout.clone();
        let cache = self.ready(layout, children);

        layout_of.size_that_fits(layout, proposal, children, cache)
    }

    fn place_children(
        &mut self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) {
        let layout_of = self.layout.clone();
        let cache = self.ready(layout, children);

        layout_of.place_children(layout, bounds, proposal, children, cache);
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
        last: bool,
    ) -> Option<f32> {
        let layout_of = self.layout.clone();
        let cache = self.ready(layout, children);

        layout_of.text_baseline(layout, proposal, children, cache, last)
    }

    fn invalidated(&mut self) {
        self.stale = true;
    }

    fn inspect_name(&self) -> String {
        self.layout.inspect_name()
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        self.layout.inspect(out);
    }
}

impl<L: CachedLayout> HostFactory for CachedFactory<L> {
    fn layout(&self) -> &dyn Any {
        self.0.as_ref()
    }

    fn same_as(&self, other: &dyn HostFactory) -> bool {
        self.0.same_as(other.layout())
    }

    fn host(&self, _: &EnvironmentValues) -> Box<dyn Host> {
        Box::new(CachedHost {
            layout: self.0.clone(),
            cache: None,
            stale: false,
        })
    }

    fn spacer_axis(&self) -> Option<Axis> {
        self.0.spacer_axis()
    }

    fn has_rows(&self) -> bool {
        self.0.has_rows()
    }
}

/// A view that arranges `children` with a layout that has a cache.
pub fn cached_container(layout: impl CachedLayout, children: Vec<View>) -> View {
    View::new(Container {
        layout: Rc::new(CachedFactory(Rc::new(layout))),
        children,
    })
}
