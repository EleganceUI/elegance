//! The tab view: a strip of tabs bound to a selection value, mounting only the active tab's
//! content. A style draws the tab bar and arranges it around the content.

use crate::accessibility::{AccessRole, AccessibilitySpec, with_accessibility};
use crate::controls::button::{Button, ButtonConfiguration, ButtonStyle, IntoLabel};
use crate::controls::control::{IndexedSelection, IntoBinding, LiveIndexedSelection};
use crate::environment::EnvironmentValues;
use crate::environment::prop::Prop;
use crate::events::focus::{FocusKey, FocusManager};
use crate::events::{KeyKind, PointerStyle};
use crate::ext::BasicView;
use crate::ext::{EventExt, LayoutExt, ModifierExt, StyleExt, TextExt};
use crate::graphics::paint::DisplayList;
use crate::graphics::shapes::{Rectangle, Shape, ShapeExt};
use crate::layout::Layout;
use crate::layout::container::ContainerLayout;
use crate::layout::modifiers::{FlexibleFrameOptions, LayoutChild, LayoutModifier};
use crate::scroll::{ScrollAxes, ScrollInfoKey, ScrollPosition, ScrollView};
use crate::stacks::{HStack, HStackLayout, VStack};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::font::{Font, Weight};
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::update::{UpdateOutcome, ViewSlot};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::throw_usage;
use elg_geometry::{
    EdgeInsets, HorizontalAlignment, Point, ProposedSize, Rect, Size, VerticalAlignment,
};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::{Binding, Scope, effect, on_scope_end, untrack};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Extra margin kept around a tab button when scrolling it into sight.
const TAB_REVEAL_MARGIN: f32 = 8.0;

/// Which side of the content the tab bar is placed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabPlacement {
    #[default]
    Top,
    Bottom,
    Leading,
    Trailing,
}

impl TabPlacement {
    /// Whether tabs are laid out side-by-side in a horizontal bar.
    pub fn is_horizontal(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

/// Type-erased equality token for a tab's selection value `T: PartialEq + 'static`.
#[derive(Clone)]
struct TabValue {
    value: Rc<dyn Any>,
    eq: fn(&dyn Any, &dyn Any) -> bool,
}

impl TabValue {
    fn new<T: PartialEq + 'static>(value: T) -> Self {
        Self {
            value: Rc::new(value),
            eq: |a, b| match (a.downcast_ref::<T>(), b.downcast_ref::<T>()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        }
    }
}

impl PartialEq for TabValue {
    fn eq(&self, other: &Self) -> bool {
        (self.eq)(self.value.as_ref(), other.value.as_ref())
    }
}

/// What a [`TabViewStyle`] draws a tab view from: the tab labels, the active tab index, selection
/// callback, placement, and the lazily mounted active content view.
#[derive(Clone)]
pub struct TabViewConfiguration {
    labels: Vec<View>,
    placement: TabPlacement,
    selection: IndexedSelection,
    content: View,
    enabled: Rc<dyn Fn() -> bool>,
    strip: Option<Rc<DynamicStripHost>>,
}

impl TabViewConfiguration {
    /// The tab labels, in order.
    pub fn labels(&self) -> &[View] {
        &self.labels
    }

    /// Which side of the content the tab bar sits on.
    pub fn placement(&self) -> TabPlacement {
        self.placement
    }

    /// The index of the currently selected tab, or none if the selection matches no tab. A tracked
    /// read.
    pub fn selected(&self) -> Option<usize> {
        self.selection.selected()
    }

    /// Selects the tab at `index`. Out-of-bounds indices are ignored.
    pub fn select(&self, index: usize) {
        self.selection.select(index);
    }

    /// The active tab's content view, switching dynamically as the selection changes.
    pub fn content(&self) -> View {
        self.content.clone()
    }

    /// False inside `.disabled(true)`. A tracked read.
    pub fn is_enabled(&self) -> bool {
        (self.enabled)()
    }
}

/// How a tab view looks. The tab view owns selection binding and lazy content mounting; the style
/// draws the tab strip and arranges it with the content.
pub trait TabViewStyle: 'static {
    fn make_body(&self, tabs: TabViewConfiguration) -> View;
}

crate::environment::define_style_key! {
    any = AnyTabViewStyle,
    key = TabViewStyleKey,
    trait = TabViewStyle,
    name = "elg.tab_view_style",
    default = UnderlineTabViewStyle,
    any_doc = "A style of tab views as the environment holds it.",
    key_doc = "The style of the tab views below, which is read when a tab view is made.",
}

/// One tab inside a [`TabView`], carrying a selection value, a label, and its content view.
pub struct Tab<T: 'static> {
    value: T,
    label: View,
    content: View,
}

#[crate::dot_helpers]
impl<T: 'static> Tab<T> {
    pub fn new(value: T, label: impl IntoLabel) -> Self {
        Self {
            value,
            label: label.into_label(),
            content: View::empty(),
        }
    }

    /// Sets the content shown while this tab is selected.
    pub fn content(mut self, content: impl IntoView) -> Self {
        self.content = content.into_view();

        self
    }
}

struct TabEntry<T: 'static> {
    value: T,
    label: View,
    content: View,
}

impl<T: 'static> ViewNode for TabEntry<T> {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, _context: &LowerContext) -> ElementId {
        throw_usage("Tab must be placed directly inside a TabView");
    }
}

impl<T: 'static> IntoView for Tab<T> {
    fn into_view(self) -> View {
        View::new(TabEntry {
            value: self.value,
            label: self.label,
            content: self.content,
        })
    }
}

impl<T: 'static> BasicView for Tab<T> {}

/// A tabbed container bound to a selection value `T`, displaying one tab's content at a time.
pub struct TabView<T: 'static> {
    selection: Binding<T>,
    placement: TabPlacement,
    tabs: Vec<(T, View, View)>,
    style: Option<AnyTabViewStyle>,
}

#[crate::dot_helpers]
impl<T: PartialEq + Clone + 'static> TabView<T> {
    pub fn new(selection: impl IntoBinding<T>) -> Self {
        Self {
            selection: selection.into_binding(),
            placement: TabPlacement::Top,
            tabs: Vec::new(),
            style: None,
        }
    }

    /// Sets which side of the content the tab bar is placed on.
    pub fn placement(mut self, placement: impl Into<TabPlacement>) -> Self {
        self.placement = placement.into();

        self
    }

    /// Appends a tab with `value`, `label`, and `content`.
    pub fn tab(mut self, value: T, label: impl IntoLabel, content: impl IntoView) -> Self {
        self.tabs
            .push((value, label.into_label(), content.into_view()));

        self
    }

    /// Appends tabs built as [`Tab`] views (used by `TabView(selected) { Tab(..) { .. } }` in
    /// `elg!`).
    pub fn tabs(mut self, views: impl IntoIterator<Item = View>) -> Self {
        for view in views {
            if let Some(entry) = view.downcast_node::<TabEntry<T>>() {
                self.tabs.push((
                    entry.value.clone(),
                    entry.label.clone(),
                    entry.content.clone(),
                ));
            } else {
                throw_usage("TabView children must be Tab views matching its selection type");
            }
        }

        self
    }

    /// Overrides the style of this tab view.
    pub fn style(mut self, style: impl TabViewStyle) -> Self {
        self.style = Some(AnyTabViewStyle::new(style));

        self
    }
}

impl<T: PartialEq + Clone + 'static> IntoView for TabView<T> {
    fn into_view(self) -> View {
        let mut values = Vec::with_capacity(self.tabs.len());
        let mut erased_values = Vec::with_capacity(self.tabs.len());
        let mut labels = Vec::with_capacity(self.tabs.len());
        let mut contents = Vec::with_capacity(self.tabs.len());

        for (value, label, content) in self.tabs {
            erased_values.push(TabValue::new(value.clone()));
            values.push(value);
            labels.push(label);
            contents.push(content);
        }

        let selection = IndexedSelection::new(self.selection, values);

        View::new(TabViewNode {
            values: erased_values,
            labels,
            contents,
            placement: self.placement,
            selection,
            style: self.style,
        })
    }
}

impl<T: PartialEq + Clone + 'static> BasicView for TabView<T> {}

/// Bridge between [`TabViewNode`] and [`UnderlineTabViewStyle`]'s dynamic strip so tab additions,
/// removals, and reorders update the strip in place without re-running `make_body`.
struct DynamicStripHost {
    initial_values: Vec<TabValue>,
    initial_labels: Vec<View>,
    attached: RefCell<Option<Rc<DynamicStripShared>>>,
}

struct TabViewShared {
    style: AnyTabViewStyle,
    selection: LiveIndexedSelection,
    label_slots: RefCell<Vec<ViewSlot>>,
    strip_host: Rc<DynamicStripHost>,
    body: RefCell<View>,
    active_tab: Rc<ActiveTabShared>,
    environment: RefCell<EnvironmentValues>,
    version: elg_reactive::State<u64>,
}

impl TabViewShared {
    fn enabled_fn(self: &Rc<Self>) -> Rc<dyn Fn() -> bool> {
        let shared = self.clone();

        Rc::new(move || {
            shared.version.get();

            let environment = shared.environment.borrow().clone();

            !environment.get::<crate::events::event_element::DisabledKey>()
        })
    }
}

struct TabViewNode {
    values: Vec<TabValue>,
    labels: Vec<View>,
    contents: Vec<View>,
    placement: TabPlacement,
    selection: IndexedSelection,
    style: Option<AnyTabViewStyle>,
}

impl ViewNode for TabViewNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<TabViewStyleKey>()));
        let live_selection = LiveIndexedSelection::new(self.selection.clone());
        let selection = live_selection.as_selection();
        let label_slots: Vec<ViewSlot> = self.labels.iter().cloned().map(ViewSlot::new).collect();
        let strip_host = Rc::new(DynamicStripHost {
            initial_values: self.values.clone(),
            initial_labels: self.labels.clone(),
            attached: RefCell::new(None),
        });
        let active_tab = Rc::new(ActiveTabShared {
            selected: selection.selected_fn(),
            values: RefCell::new(self.values.clone()),
            contents: RefCell::new(self.contents.clone()),
            slot: RefCell::default(),
            host: Cell::new(None),
            context: RefCell::new(None),
        });
        let shared = Rc::new(TabViewShared {
            style: style.clone(),
            selection: live_selection,
            label_slots: RefCell::new(label_slots),
            strip_host: strip_host.clone(),
            body: RefCell::new(View::empty()),
            active_tab: active_tab.clone(),
            environment: RefCell::new(context.environment().clone()),
            version: elg_reactive::State::new(0_u64),
        });
        let config = TabViewConfiguration {
            labels: shared
                .label_slots
                .borrow()
                .iter()
                .map(ViewSlot::view)
                .collect(),
            placement: self.placement,
            selection,
            content: View::new(ActiveTabContent { shared: active_tab }),
            enabled: shared.enabled_fn(),
            strip: Some(strip_host),
        };
        let body = style.0.make_body(config);
        *shared.body.borrow_mut() = body.clone();

        let id = body.lower(context);

        context.tree().keep_binding(id, "tab_view_shared", shared);

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> UpdateOutcome {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<TabViewNode>())
        else {
            return UpdateOutcome::Failed;
        };

        if self.placement != old.placement {
            return UpdateOutcome::Failed;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "tab_view_shared")
            .and_then(|entry| entry.downcast::<TabViewShared>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        *shared.active_tab.values.borrow_mut() = self.values.clone();
        *shared.active_tab.contents.borrow_mut() = self.contents.clone();
        *shared.environment.borrow_mut() = context.environment().clone();
        shared.version.set(shared.version.peek() + 1);

        let next_selected = untrack(|| self.selection.selected());
        let next_value = next_selected.and_then(|idx| self.values.get(idx));

        shared
            .active_tab
            .reconcile_by_value(next_selected, next_value);

        if let Some(strip) = shared.strip_host.attached.borrow().clone() {
            strip.reconcile(&self.values, &self.labels, context.environment());
            shared.selection.update(self.selection.clone());

            return UpdateOutcome::Updated;
        }

        // Custom TabViewStyle path: keep existing body when tab values and order match; otherwise
        // re-run `make_body` and update in place so `ActiveTabContent` stays mounted.
        if self.values == old.values {
            for (slot, label) in shared.label_slots.borrow().iter().zip(&self.labels) {
                slot.update(label);
            }

            shared.selection.update(self.selection.clone());

            return UpdateOutcome::Updated;
        }

        shared.selection.update(self.selection.clone());

        let next_slots: Vec<ViewSlot> = self.labels.iter().cloned().map(ViewSlot::new).collect();
        *shared.label_slots.borrow_mut() = next_slots.clone();

        let config = TabViewConfiguration {
            labels: next_slots.iter().map(ViewSlot::view).collect(),
            placement: self.placement,
            selection: shared.selection.as_selection(),
            content: View::new(ActiveTabContent {
                shared: shared.active_tab.clone(),
            }),
            enabled: shared.enabled_fn(),
            strip: None,
        };
        let next_body = shared.style.0.make_body(config);
        let prev_body = shared.body.borrow().clone();
        let outcome = next_body.update_outcome(&prev_body, id, 0, context);

        match outcome {
            UpdateOutcome::Updated => {
                *shared.body.borrow_mut() = next_body;
                UpdateOutcome::Updated
            }
            UpdateOutcome::Replaced(made) => {
                *shared.body.borrow_mut() = next_body;
                context.tree().keep_binding(made, "tab_view_shared", shared);
                UpdateOutcome::Replaced(made)
            }
            UpdateOutcome::Failed => UpdateOutcome::Failed,
        }
    }
}

/// Shared state between [`TabViewNode`] and [`ActiveTabContent`] so parent updates can reconcile
/// the currently active tab's content in place without losing its mounted state.
struct ActiveTabShared {
    selected: Rc<dyn Fn() -> Option<usize>>,
    values: RefCell<Vec<TabValue>>,
    contents: RefCell<Vec<View>>,
    slot: RefCell<ActiveSlot>,
    host: Cell<Option<ElementId>>,
    context: RefCell<Option<LowerContext>>,
}

impl ActiveTabShared {
    fn reconcile_by_value(&self, next_selected: Option<usize>, next_value: Option<&TabValue>) {
        let Some(host_id) = self.host.get() else {
            return;
        };
        let Some(host_ctx) = self.context.borrow().clone() else {
            return;
        };
        let Some(next_idx) = next_selected else {
            return;
        };
        let Some(next_val) = next_value.cloned() else {
            return;
        };

        let Some((child_id, prev_view, scope)) = ({
            let mut active = self.slot.borrow_mut();
            let same_tab = active.value.as_ref().is_some_and(|prev| *prev == next_val);

            if !same_tab {
                None
            } else if let (Some(child_id), Some(prev_view)) = (active.element, active.view.clone())
            {
                Some((child_id, prev_view, active.scope.take()))
            } else {
                None
            }
        }) else {
            return;
        };

        let Some(next_view) = self.contents.borrow().get(next_idx).cloned() else {
            self.slot.borrow_mut().scope = scope;
            return;
        };

        let outcome = match &scope {
            Some(scope) => scope
                .run(|| untrack(|| next_view.update_outcome(&prev_view, child_id, 0, &host_ctx))),
            None => UpdateOutcome::Failed,
        };

        match outcome {
            UpdateOutcome::Updated => {
                let mut active = self.slot.borrow_mut();
                active.index = Some(next_idx);
                active.value = Some(next_val);
                active.scope = scope;
                active.view = Some(next_view);
            }
            UpdateOutcome::Replaced(made) => {
                host_ctx
                    .tree()
                    .replace_child_and_keep_scope(host_id, child_id, made);

                let mut active = self.slot.borrow_mut();
                active.index = Some(next_idx);
                active.value = Some(next_val);
                active.scope = scope;
                active.element = Some(made);
                active.view = Some(next_view);
            }
            UpdateOutcome::Failed => {
                drop(scope);
                host_ctx.tree().remove(child_id);

                let fresh = Scope::new();
                let child = fresh.run(|| untrack(|| next_view.lower(&host_ctx)));
                host_ctx.tree().attach(host_id, child);
                host_ctx.tree().invalidate_layout(host_id);

                let mut active = self.slot.borrow_mut();
                active.index = Some(next_idx);
                active.value = Some(next_val);
                active.scope = Some(fresh);
                active.element = Some(child);
                active.view = Some(next_view);
            }
        }
    }
}

/// Mounts only the currently selected tab's content view, disposing the previous tab's scope when
/// switching tabs.
struct ActiveTabContent {
    shared: Rc<ActiveTabShared>,
}

#[derive(Default)]
struct ActiveSlot {
    index: Option<usize>,
    value: Option<TabValue>,
    view: Option<View>,
    scope: Option<Scope>,
    element: Option<ElementId>,
}

struct ActiveTabElement;

impl ElementKind for ActiveTabElement {
    fn name(&self) -> &'static str {
        "TabContent"
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        layout
            .children(id)
            .first()
            .copied()
            .map_or(Size::default(), |child| {
                layout.size_that_fits(child, proposal)
            })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(child) = layout.children(id).first().copied() {
            layout.place(child, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(child) = layout.children(id).first().copied() {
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
        layout
            .children(id)
            .first()
            .copied()
            .is_some_and(|child| layout.hit_test(child, point, path))
    }
}

impl ViewNode for ActiveTabContent {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|o| o.downcast_ref::<ActiveTabContent>())
            .is_some_and(|o| Rc::ptr_eq(&self.shared, &o.shared))
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(ActiveTabElement);
        let shared = self.shared.clone();
        let context = context.clone();

        shared.host.set(Some(id));
        *shared.context.borrow_mut() = Some(context.clone());

        let cleanup = shared.clone();
        on_scope_end(move || {
            let mut slot = cleanup.slot.borrow_mut();
            drop(slot.scope.take());
            slot.element = None;
            slot.view = None;
            slot.index = None;
            slot.value = None;
        });

        effect(move || {
            let next = (shared.selected)();
            let next_value = next.and_then(|index| shared.values.borrow().get(index).cloned());
            let already_same = {
                let mut active = shared.slot.borrow_mut();
                let same = match (&active.value, &next_value) {
                    (Some(prev), Some(curr)) => active.element.is_some() && prev == curr,
                    (None, None) => active.element.is_none(),
                    _ => false,
                };
                if same {
                    active.index = next;
                }
                same
            };

            if already_same {
                return;
            }

            // End the previous tab's scope before removing its element tree.
            let (old_scope, old_element) = {
                let mut active = shared.slot.borrow_mut();
                active.index = next;
                active.value = next_value;
                active.view = None;
                (active.scope.take(), active.element.take())
            };

            drop(old_scope);
            if let Some(old) = old_element {
                context.tree().remove(old);
            }

            let next_view = next.and_then(|index| shared.contents.borrow().get(index).cloned());

            if let Some(view) = next_view {
                let scope = Scope::new();
                let child = scope.run(|| untrack(|| view.lower(&context)));
                context.tree().attach(id, child);

                let mut active = shared.slot.borrow_mut();
                active.scope = Some(scope);
                active.element = Some(child);
                active.view = Some(view);
            }

            context.tree().invalidate_layout(id);
        });

        id
    }
}

struct UnderlineTabButtonStyle {
    selected: Rc<dyn Fn() -> bool>,
    placement: TabPlacement,
}

impl ButtonStyle for UnderlineTabButtonStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let (state, selected) = (button.clone(), self.selected.clone());
        let foreground = Prop::from_environment(move |environment: &EnvironmentValues| {
            if !state.is_enabled() {
                environment.color(ThemeColor::Tertiary)
            } else if selected() || state.is_hovered() {
                environment.color(ThemeColor::Primary)
            } else {
                environment.color(ThemeColor::Secondary)
            }
        });

        let selected_bar = self.selected.clone();
        let indicator = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if selected_bar() {
                environment.get::<TintKey>()
            } else {
                Color::CLEAR
            })
        });

        let state = button.clone();
        let hover_bg = Prop::from_environment(move |environment: &EnvironmentValues| {
            let color = if !state.is_enabled() {
                Color::CLEAR
            } else if state.is_pressed() {
                environment.color(ThemeColor::Outline).with_opacity(0.32)
            } else if state.is_hovered() {
                environment.color(ThemeColor::Outline).with_opacity(0.16)
            } else {
                Color::CLEAR
            };
            ShapeStyle::Color(color)
        });

        let state = button.clone();
        let cursor = Prop::from_fn(move || {
            if state.is_enabled() {
                PointerStyle::Pointer
            } else {
                PointerStyle::Automatic
            }
        });

        let label = button
            .label()
            .font(Font::platform(13.0, Weight::Medium))
            .foreground_style(foreground)
            .fixed_size_axes(true, false)
            .padding_insets(EdgeInsets::symmetric(12.0, 8.0));

        let body = if self.placement.is_horizontal() {
            let bar = Rectangle.fill(indicator).frame_flexible(
                FlexibleFrameOptions::default()
                    .max_width(f32::INFINITY)
                    .min_height(2.0)
                    .max_height(2.0),
            );
            let align = match self.placement {
                TabPlacement::Top => elg_geometry::Alignment::BOTTOM,
                TabPlacement::Bottom => elg_geometry::Alignment::TOP,
                _ => unreachable!(),
            };

            label.overlay_aligned(bar, align)
        } else {
            let bar = Rectangle.fill(indicator).frame_flexible(
                FlexibleFrameOptions::default()
                    .min_width(2.0)
                    .max_width(2.0)
                    .max_height(f32::INFINITY),
            );
            let align = match self.placement {
                TabPlacement::Leading => elg_geometry::Alignment::TRAILING,
                TabPlacement::Trailing => elg_geometry::Alignment::LEADING,
                _ => unreachable!(),
            };

            label
                .frame_flexible(
                    FlexibleFrameOptions::default()
                        .max_width(f32::INFINITY)
                        .alignment(elg_geometry::Alignment::LEADING),
                )
                .overlay_aligned(bar, align)
        };

        body.background_in(hover_bg, Shape::rounded_rectangle(6.0))
            .pointer_style(cursor)
    }
}

/// Vertical tab strip layout: sizes horizontally to the widest tab label (clamped to the
/// proposed width) and stretches every tab button to that uniform width so hover fills and
/// indicator bars align flush against the divider.
#[derive(Debug, Clone, Copy, PartialEq)]
struct VerticalTabStripLayout {
    spacing: f32,
}

impl ContainerLayout for VerticalTabStripLayout {
    fn same_as(&self, other: &dyn Any) -> bool {
        crate::view::same_value(self, other)
    }

    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        let mut max_w = 0.0_f32;
        let mut total_h = 0.0_f32;

        for (i, child) in children.iter().enumerate() {
            let size = child.size_that_fits(layout, ProposedSize::default());
            max_w = max_w.max(size.width);
            total_h += size.height;
            if i > 0 {
                total_h += self.spacing;
            }
        }

        if let Some(limit) = proposal.width
            && limit.is_finite()
        {
            max_w = max_w.min(limit.max(0.0));
        }

        let height = proposal
            .height
            .filter(|h| h.is_finite())
            .map_or(total_h, |h| h.max(total_h));

        Size::new(max_w, height)
    }

    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        _proposal: ProposedSize,
        children: &[LayoutChild],
    ) {
        let child_proposal = ProposedSize {
            width: Some(bounds.width.max(0.0)),
            height: None,
        };
        let mut y = bounds.y;

        for child in children {
            let size = child.size_that_fits(layout, child_proposal);
            child.place(layout, Point::new(bounds.x, y), child_proposal);
            y += size.height + self.spacing;
        }
    }
}

/// Sizes a scrollable tab strip to its content's natural thickness on the cross axis while taking
/// the offered length along the scrolling axis (and clamping a vertical sidebar's width to the
/// offered width so it never overflows a narrow container).
#[derive(Debug, Clone, Copy, PartialEq)]
struct TabStripCrossAxis {
    horizontal: bool,
}

impl LayoutModifier for TabStripCrossAxis {
    fn same_as(&self, other: &dyn Any) -> bool {
        crate::view::same_value(self, other)
    }

    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size {
        if self.horizontal {
            content.size_that_fits(
                layout,
                ProposedSize {
                    width: proposal.width,
                    height: None,
                },
            )
        } else {
            let mut size = content.size_that_fits(
                layout,
                ProposedSize {
                    width: None,
                    height: proposal.height,
                },
            );

            if let Some(limit) = proposal.width
                && limit.is_finite()
            {
                size.width = size.width.min(limit.max(0.0));
            }

            size
        }
    }

    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        _proposal: ProposedSize,
        content: LayoutChild,
    ) {
        content.place(
            layout,
            Point::new(bounds.x, bounds.y),
            ProposedSize {
                width: Some(bounds.width.max(0.0)),
                height: Some(bounds.height.max(0.0)),
            },
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RevealMode {
    Immediate,
    Animated,
}

struct MountedTab {
    value: TabValue,
    label_slot: ViewSlot,
    index: Rc<Cell<usize>>,
    element: ElementId,
    scope: Scope,
}

struct DynamicStripState {
    mounted: Vec<MountedTab>,
    element: Option<ElementId>,
    context: Option<LowerContext>,
    laid_out: bool,
    pending_reveal: Option<RevealMode>,
    last_selected: Option<(usize, TabValue)>,
}

struct DynamicStripShared {
    placement: TabPlacement,
    selection: IndexedSelection,
    scroll_position: ScrollPosition,
    state: RefCell<DynamicStripState>,
}

impl DynamicStripShared {
    fn new(
        placement: TabPlacement,
        selection: IndexedSelection,
        scroll_position: ScrollPosition,
    ) -> Self {
        Self {
            placement,
            selection,
            scroll_position,
            state: RefCell::new(DynamicStripState {
                mounted: Vec::new(),
                element: None,
                context: None,
                laid_out: false,
                pending_reveal: Some(RevealMode::Immediate),
                last_selected: None,
            }),
        }
    }

    fn build_tab_button(
        &self,
        value: TabValue,
        label: View,
        index: usize,
        context: &LowerContext,
    ) -> MountedTab {
        let label_slot = ViewSlot::new(label);
        let index_cell = Rc::new(Cell::new(index));
        let chosen = self.selection.clone();
        let choose = self.selection.clone();
        let is_selected_idx = index_cell.clone();
        let select_idx = index_cell.clone();
        let is_selected: Rc<dyn Fn() -> bool> =
            Rc::new(move || chosen.selected() == Some(is_selected_idx.get()));
        let button = Button::new(label_slot.view(), move || choose.select(select_idx.get()))
            .style(UnderlineTabButtonStyle {
                selected: is_selected.clone(),
                placement: self.placement,
            })
            .into_view();
        let accessible = with_accessibility(
            button,
            AccessibilitySpec {
                role: Some(AccessRole::Tab),
                selected: Some(is_selected),
                ..AccessibilitySpec::default()
            },
        );
        let scope = Scope::new();
        let element = scope.run(|| untrack(|| accessible.lower(context)));

        MountedTab {
            value,
            label_slot,
            index: index_cell,
            element,
            scope,
        }
    }

    fn button_at(&self, index: usize) -> Option<ElementId> {
        self.state
            .borrow()
            .mounted
            .get(index)
            .map(|tab| tab.element)
    }

    fn focus_manager(&self) -> Option<FocusManager> {
        let context = self.state.borrow().context.clone()?;

        untrack(|| context.environment().get::<FocusKey>())
    }

    /// Reconciles the strip's tab buttons in place by [`TabValue`], preserving existing button
    /// elements and label subtrees while adding, removing, and reordering as needed.
    fn reconcile(&self, values: &[TabValue], labels: &[View], outer_env: &EnvironmentValues) {
        let (strip_id, updated_ctx, mut remaining) = {
            let mut state = self.state.borrow_mut();
            let Some(strip_id) = state.element else {
                return;
            };
            let Some(prev_ctx) = state.context.clone() else {
                return;
            };

            let mut env = outer_env.clone();
            let scroll_info = untrack(|| prev_ctx.environment().get::<ScrollInfoKey>());
            env.set::<ScrollInfoKey>(scroll_info);
            let updated_ctx = prev_ctx.with_environment(env);

            state.context = Some(updated_ctx.clone());

            let remaining: Vec<Option<MountedTab>> = std::mem::take(&mut state.mounted)
                .into_iter()
                .map(Some)
                .collect();

            (strip_id, updated_ctx, remaining)
        };

        let tree = updated_ctx.tree();
        let mut next_mounted = Vec::with_capacity(values.len());
        let mut structure_changed = false;

        for (new_idx, (value, label)) in values.iter().zip(labels).enumerate() {
            let matched = remaining
                .iter_mut()
                .find(|slot| slot.as_ref().is_some_and(|tab| tab.value == *value))
                .and_then(Option::take);

            if let Some(tab) = matched {
                tab.index.set(new_idx);
                tab.label_slot.update(label);
                next_mounted.push(tab);
            } else {
                let tab =
                    self.build_tab_button(value.clone(), label.clone(), new_idx, &updated_ctx);
                tree.attach(strip_id, tab.element);
                next_mounted.push(tab);
                structure_changed = true;
            }
        }

        for removed in remaining.into_iter().flatten() {
            // End each removed tab's scope before removing its element subtree.
            drop(removed.scope);
            tree.remove(removed.element);
            structure_changed = true;
        }

        let order: Vec<ElementId> = next_mounted.iter().map(|tab| tab.element).collect();
        let prev_children = tree.children(strip_id);

        if prev_children != order {
            tree.set_child_order(strip_id, &order);
            structure_changed = true;
        }

        self.state.borrow_mut().mounted = next_mounted;

        if structure_changed {
            tree.invalidate_layout(strip_id);
        }
    }

    fn finish_reveal(&self) {
        let (mode, strip_id, tree, button_id) = {
            let mut state = self.state.borrow_mut();
            let Some(mode) = state.pending_reveal.take() else {
                return;
            };
            let Some(strip_id) = state.element else {
                return;
            };
            let Some(tree) = state.context.as_ref().map(|ctx| ctx.tree().clone()) else {
                return;
            };
            let selected = untrack(|| self.selection.selected());
            let button_id = selected.and_then(|idx| state.mounted.get(idx).map(|tab| tab.element));

            (mode, strip_id, tree, button_id)
        };

        let Some(button_id) = button_id else {
            return;
        };
        let Some(scroll_id) = find_scroll_ancestor(&tree, strip_id) else {
            return;
        };

        match mode {
            RevealMode::Immediate => {
                let Some(button_frame) = tree.frame(button_id) else {
                    return;
                };
                let Some(viewport) = tree.frame(scroll_id) else {
                    return;
                };
                let current = untrack(|| self.scroll_position.offset());
                let target = compute_reveal_offset(
                    self.placement.is_horizontal(),
                    button_frame,
                    viewport,
                    current,
                );

                if target != current {
                    self.scroll_position.scroll_to_offset(target, false);
                }
            }
            RevealMode::Animated => {
                tree.reveal_in(scroll_id, button_id);
            }
        }
    }
}

fn find_scroll_ancestor(tree: &TreeRef, start: ElementId) -> Option<ElementId> {
    let mut above = tree.parent(start);

    while let Some(ancestor) = above {
        if tree.scrolls_content(ancestor) {
            return Some(ancestor);
        }

        above = tree.parent(ancestor);
    }

    None
}

fn compute_reveal_offset(horizontal: bool, button: Rect, viewport: Rect, current: Point) -> Point {
    let fit = |start: f32, length: f32, view: f32, current: f32| {
        let start = start - TAB_REVEAL_MARGIN;
        let length = length + 2.0 * TAB_REVEAL_MARGIN;

        if start < current || length > view {
            start.max(0.0)
        } else if start + length > current + view {
            (start + length - view).max(0.0)
        } else {
            current
        }
    };
    let mut target = current;

    if horizontal {
        target.x = fit(
            button.x - viewport.x,
            button.width,
            viewport.width,
            current.x,
        );
    } else {
        target.y = fit(
            button.y - viewport.y,
            button.height,
            viewport.height,
            current.y,
        );
    }

    target
}

struct TabStripElement {
    placement: TabPlacement,
    shared: Rc<DynamicStripShared>,
}

impl TabStripElement {
    fn layout_children(layout: &Layout<'_>, id: ElementId) -> Vec<LayoutChild> {
        layout
            .layout_children(id)
            .into_iter()
            .map(LayoutChild::new)
            .collect()
    }
}

impl ElementKind for TabStripElement {
    fn name(&self) -> &'static str {
        "TabStrip"
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let children = Self::layout_children(layout, id);

        if self.placement.is_horizontal() {
            HStackLayout {
                alignment: VerticalAlignment::Center,
                spacing: Some(2.0),
            }
            .size_that_fits(layout, proposal, &children)
        } else {
            VerticalTabStripLayout { spacing: 2.0 }.size_that_fits(layout, proposal, &children)
        }
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        let children = Self::layout_children(layout, id);

        if self.placement.is_horizontal() {
            HStackLayout {
                alignment: VerticalAlignment::Center,
                spacing: Some(2.0),
            }
            .place_children(layout, bounds, proposal, &children);
        } else {
            VerticalTabStripLayout { spacing: 2.0 }
                .place_children(layout, bounds, proposal, &children);
        }

        let needs_sync = {
            let mut state = self.shared.state.borrow_mut();
            let first = !state.laid_out;
            state.laid_out = true;
            first || state.pending_reveal.is_some()
        };

        if needs_sync {
            layout.request_sync(id);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let begin = list.mark();

        for child in layout.paint_order(id) {
            let before = list.mark();

            layout.paint(child, list);
            list.draw_rings_behind(begin, before);
        }
    }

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

struct DynamicTabStrip {
    shared: Rc<DynamicStripShared>,
    initial_values: Vec<TabValue>,
    initial_labels: Vec<View>,
}

impl ViewNode for DynamicTabStrip {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(TabStripElement {
            placement: self.shared.placement,
            shared: self.shared.clone(),
        });

        let mut mounted = Vec::with_capacity(self.initial_values.len());

        for (index, (value, label)) in self
            .initial_values
            .iter()
            .zip(&self.initial_labels)
            .enumerate()
        {
            let tab = self
                .shared
                .build_tab_button(value.clone(), label.clone(), index, context);
            context.tree().attach(id, tab.element);
            mounted.push(tab);
        }

        {
            let mut state = self.shared.state.borrow_mut();
            state.mounted = mounted;
            state.element = Some(id);
            state.context = Some(context.clone());
        }

        let syncing = self.shared.clone();
        context
            .tree()
            .register_sync(id, Rc::new(move || syncing.finish_reveal()));

        let cleanup = self.shared.clone();
        on_scope_end(move || {
            let mut state = cleanup.state.borrow_mut();
            let mounted = std::mem::take(&mut state.mounted);
            drop(mounted);
            state.element = None;
            state.context = None;
        });

        let shared = self.shared.clone();
        let tree = context.tree().clone();
        effect(move || {
            let next_index = shared.selection.selected();
            let (should_reveal, button_id, laid_out) = {
                let mut state = shared.state.borrow_mut();
                let next_pair = next_index
                    .and_then(|idx| state.mounted.get(idx).map(|tab| (idx, tab.value.clone())));

                if state.last_selected == next_pair {
                    return;
                }

                state.last_selected = next_pair;

                let button_id =
                    next_index.and_then(|idx| state.mounted.get(idx).map(|tab| tab.element));

                if !state.laid_out {
                    state.pending_reveal = Some(RevealMode::Immediate);
                    return;
                }

                (button_id.is_some(), button_id, state.laid_out)
            };

            if !should_reveal || !laid_out {
                return;
            }

            let Some(button_id) = button_id else {
                return;
            };

            if tree.needs_arrange(id) || tree.frame(button_id).is_none() {
                shared.state.borrow_mut().pending_reveal = Some(RevealMode::Animated);
                tree.request_sync(id);
            } else if let Some(scroll_id) = find_scroll_ancestor(&tree, id) {
                tree.reveal_in(scroll_id, button_id);
            }
        });

        id
    }
}

/// The default tab view look: a tab strip with an accent indicator bar along the active tab,
/// separated from the content by a thin hairline.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnderlineTabViewStyle;

impl TabViewStyle for UnderlineTabViewStyle {
    fn make_body(&self, tabs: TabViewConfiguration) -> View {
        let placement = tabs.placement();
        let horizontal = placement.is_horizontal();
        let scroll_position = ScrollPosition::new();
        let strip_shared = Rc::new(DynamicStripShared::new(
            placement,
            tabs.selection.clone(),
            scroll_position.clone(),
        ));

        let (initial_values, initial_labels) = if let Some(host) = &tabs.strip {
            *host.attached.borrow_mut() = Some(strip_shared.clone());
            (host.initial_values.clone(), host.initial_labels.clone())
        } else {
            let values = (0..tabs.labels().len()).map(TabValue::new).collect();
            (values, tabs.labels().to_vec())
        };

        let strip_view = View::new(DynamicTabStrip {
            shared: strip_shared.clone(),
            initial_values,
            initial_labels,
        });

        let nav = tabs.clone();
        let nav_strip = strip_shared;
        // Handle tab arrow keys inside the ScrollView so it does not consume them for scrolling.
        let strip_with_keys = strip_view.on_key(move |event| {
            if event.kind != KeyKind::Down || !untrack(|| nav.is_enabled()) {
                return false;
            }

            let count = nav.selection.len();

            if count == 0 {
                return false;
            }

            let next = match (horizontal, event.key) {
                (true, Key::Right) | (false, Key::Down) => {
                    let current = untrack(|| nav.selected()).unwrap_or(0) as isize;
                    (current + 1).rem_euclid(count as isize) as usize
                }
                (true, Key::Left) | (false, Key::Up) => {
                    let current = untrack(|| nav.selected()).unwrap_or(0) as isize;
                    (current - 1).rem_euclid(count as isize) as usize
                }
                (_, Key::Home) => 0,
                (_, Key::End) => count - 1,
                _ => return false,
            };

            nav.select(next);

            if untrack(|| nav.selected()) == Some(next)
                && let (Some(focus), Some(button_id)) =
                    (nav_strip.focus_manager(), nav_strip.button_at(next))
                && let Some(target) = focus.first_focusable(button_id)
            {
                focus.focus(Some(target), true, true);
            }

            true
        });

        let scroll_axes = if horizontal {
            ScrollAxes::Horizontal
        } else {
            ScrollAxes::Vertical
        };
        let strip = ScrollView::new(strip_with_keys)
            .axes(scroll_axes)
            .position(scroll_position)
            .layout_modifier(TabStripCrossAxis { horizontal });

        let divider = if horizontal {
            Rectangle.fill(ThemeColor::Outline).frame_flexible(
                FlexibleFrameOptions::default()
                    .max_width(f32::INFINITY)
                    .min_height(1.0)
                    .max_height(1.0),
            )
        } else {
            Rectangle.fill(ThemeColor::Outline).frame_flexible(
                FlexibleFrameOptions::default()
                    .min_width(1.0)
                    .max_width(1.0)
                    .max_height(f32::INFINITY),
            )
        };

        let content = tabs
            .content()
            .frame_flexible(
                FlexibleFrameOptions::default()
                    .max_width(f32::INFINITY)
                    .max_height(f32::INFINITY)
                    .alignment(elg_geometry::Alignment::TOP_LEADING),
            )
            .clipped();

        match placement {
            TabPlacement::Top => VStack::new()
                .alignment(HorizontalAlignment::Leading)
                .spacing(0.0)
                .child(strip)
                .child(divider)
                .child(content)
                .into_view(),
            TabPlacement::Bottom => VStack::new()
                .alignment(HorizontalAlignment::Leading)
                .spacing(0.0)
                .child(content)
                .child(divider)
                .child(strip)
                .into_view(),
            TabPlacement::Leading => HStack::new()
                .alignment(VerticalAlignment::Top)
                .spacing(0.0)
                .child(strip)
                .child(divider)
                .child(content)
                .into_view(),
            TabPlacement::Trailing => HStack::new()
                .alignment(VerticalAlignment::Top)
                .spacing(0.0)
                .child(content)
                .child(divider)
                .child(strip)
                .into_view(),
        }
    }
}
