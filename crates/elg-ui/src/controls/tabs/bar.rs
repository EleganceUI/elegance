//! The bar of tabs: what is in it is any views, in any order, and the tabs among them, wherever they are, say to the
//! bar that they are there. It scrolls when it is out of room, keeps the selected tab in sight and moves between tabs
//! with the keys.

use super::item::TabItemNode;
use super::style::{AnyTabStyle, TabBarConfiguration, TabStyle, TabStyleKey};
use super::{DEFAULT_TAB_SPACING, TabPlacement, TabTarget, TabValue};
use crate::controls::control::IntoBinding;
use crate::environment::prop::{IntoProp, Number, Prop};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::focus::{FocusKey, FocusManager, can_have_focus};
use crate::events::{KeyEvent, KeyKind};
use crate::ext::{BasicView, EventExt, LayoutExt, ModifierExt};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::layout::container::ContainerLayout;
use crate::layout::frame::{FrameOptions, Length};
use crate::layout::modifiers::{LayoutChild, LayoutModifier};
use crate::router::{Navigator, RouterKey};
use crate::scroll::{ScrollAxes, ScrollFit, ScrollPosition, ScrollView};
use crate::stacks::{HStackLayout, VStackLayout};
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::update::{UpdateOutcome, watch_owned_children};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Axis, HorizontalAlignment, Point, ProposedSize, Rect, Size, VerticalAlignment};
use elg_platform::Key;
use elg_reactive::{Binding, Computed, State, batch, effect, on_scope_end, untrack};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Extra margin kept around a tab when scrolling it into sight.
const TAB_REVEAL_MARGIN: f32 = 8.0;

/// The bar that the views below are in, for the tabs among them.
pub(super) struct TabBarKey;

impl EnvironmentKey for TabBarKey {
    type Value = Option<Rc<Bar>>;

    const NAME: &'static str = "elg.tab_bar";

    fn default_value(_: &EnvironmentValues) -> Self::Value {
        None
    }
}

/// What a bar selects among its tabs with, whatever the type of the values is.
#[derive(Clone)]
pub(super) struct TabSelection {
    current: Rc<dyn Fn() -> TabValue>,
    set: Rc<dyn Fn(&TabValue)>,
    takes: fn(&TabValue) -> bool,
}

impl TabSelection {
    pub(super) fn of<T: PartialEq + Clone + 'static>(selection: Binding<T>) -> Self {
        Self {
            current: Rc::new(move || TabValue::new(selection.get())),
            set: Rc::new(move |value| {
                if let Some(value) = value.downcast::<T>() {
                    selection.set(value.clone());
                }
            }),
            takes: |value| value.downcast::<T>().is_some(),
        }
    }
}

/// How wide each tab of a bar can be.
#[derive(Clone, PartialEq, Default)]
pub(super) struct TabLimits {
    pub min: Option<Prop<f32>>,
    pub max: Option<Prop<f32>>,
}

impl TabLimits {
    /// Whether tabs that were made with the one can take the other: a style draws a tab with limits in another way.
    pub(super) fn like(&self, other: &Self) -> bool {
        self.are_some() == other.are_some()
    }

    fn are_some(&self) -> bool {
        self.min.is_some() || self.max.is_some()
    }
}

/// The content of a tab of a [`TabView`](super::TabView).
#[derive(Clone)]
pub(super) struct Page {
    pub view: View,
    /// Rises when the tab is given other content.
    pub revision: u64,
}

/// A tab that is in a bar.
pub(super) struct BarTab {
    /// Its number, which no other tab of the program has.
    pub id: u64,
    pub target: RefCell<TabTarget>,
    pub page: RefCell<Option<Page>>,
    pub on_close: RefCell<Option<Rc<dyn Fn()>>>,
    /// The control that takes the presses, once it is made.
    pub control: Cell<Option<ElementId>>,
}

impl BarTab {
    pub(super) fn new(target: TabTarget, page: Option<View>) -> Self {
        thread_local! {
            static NEXT: Cell<u64> = const { Cell::new(0) };
        }

        Self {
            id: NEXT.replace(NEXT.get() + 1),
            target: RefCell::new(target),
            page: RefCell::new(page.map(|view| Page { view, revision: 0 })),
            on_close: RefCell::new(None),
            control: Cell::new(None),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reveal {
    Immediate,
    Animated,
}

/// One of the views in the lane, and the element it made.
struct LaneItem {
    view: View,
    element: ElementId,
}

/// The lane of a bar, which is what scrolls, once it is mounted.
#[derive(Default)]
struct Lane {
    element: Option<ElementId>,
    context: Option<LowerContext>,
    items: Vec<LaneItem>,
    /// The tabs in the order they were laid out in.
    order: Vec<u64>,
    laid_out: bool,
    /// The selected tab and its place among the others when it was last brought into sight.
    seen: Option<(u64, usize)>,
    reveal: Option<Reveal>,
    /// A tab that had focus and is being closed, and the one that gets focus when it is gone.
    closing: Option<(ElementId, ElementId)>,
}

/// What the tabs of a bar, its lane and the content beside it share.
pub(super) struct Bar {
    pub placement: TabPlacement,
    pub style: AnyTabStyle,
    /// Whether the content of its tabs is shown, as in a [`TabView`](super::TabView).
    pub shows_pages: bool,
    spacing: Cell<f32>,
    /// How wide each tab can be, and the environment that this is read in.
    limits: State<(TabLimits, EnvironmentValues)>,
    selection: RefCell<Option<TabSelection>>,
    /// The router that the tabs with routes go to them in.
    navigator: RefCell<Navigator>,
    /// What the bar is in.
    environment: RefCell<EnvironmentValues>,
    /// The tabs in it, in the order they came.
    tabs: RefCell<Vec<Rc<BarTab>>>,
    /// Rises when a tab comes, goes or changes.
    version: State<u64>,
    chosen: Cell<Option<Computed<Option<u64>>>>,
    scroll: ScrollPosition,
    lane: RefCell<Lane>,
}

impl Bar {
    pub(super) fn new(
        selection: Option<TabSelection>,
        placement: TabPlacement,
        spacing: f32,
        limits: TabLimits,
        style: AnyTabStyle,
        shows_pages: bool,
        environment: &EnvironmentValues,
    ) -> Rc<Self> {
        let bar = Rc::new(Self {
            placement,
            style,
            shows_pages,
            spacing: Cell::new(spacing),
            limits: State::new((limits, environment.clone())),
            selection: RefCell::new(selection),
            navigator: RefCell::new(untrack(|| environment.get::<RouterKey>())),
            environment: RefCell::new(environment.clone()),
            tabs: RefCell::default(),
            version: State::new(0),
            chosen: Cell::new(None),
            scroll: ScrollPosition::new(),
            lane: RefCell::default(),
        });
        let weak = Rc::downgrade(&bar);

        bar.chosen.set(Some(Computed::new(move || {
            weak.upgrade().and_then(|bar| bar.find_chosen())
        })));

        bar
    }

    /// The tab that is selected: the first with the value of the selection, or else the first of those whose route
    /// is the closest to where the router is.
    fn find_chosen(&self) -> Option<u64> {
        self.version.get();

        let selection = self.selection.borrow().clone();
        let current = selection.map(|selection| (selection.current)());
        let navigator = self.navigator.borrow().clone();
        let mut closest = None;

        for tab in self.tabs.borrow().iter() {
            match &*tab.target.borrow() {
                TabTarget::Value(value) if Some(value) == current.as_ref() => return Some(tab.id),
                TabTarget::Value(_) => {}
                TabTarget::Route(target) => {
                    let closeness = target.closeness(&navigator);

                    if closeness > closest.map(|(closeness, _)| closeness) {
                        closest = closeness.map(|closeness| (closeness, tab.id));
                    }
                }
            }
        }

        closest.map(|(_, id)| id)
    }

    /// Whether the tabs have a least or a largest width, for which what a style makes of one has to be as wide as it is
    /// offered.
    pub(super) fn limits_tabs(&self) -> bool {
        self.limits.peek().0.are_some()
    }

    /// Holds the `body` of a tab to the limits.
    pub(super) fn limited(&self, body: View) -> View {
        if !self.limits_tabs() {
            return body;
        }

        let limits = self.limits;
        // Not a number is no limit.
        let limit = |of: fn(&TabLimits) -> &Option<Prop<f32>>| {
            Prop::from_fn(move || {
                let (limits, environment) = limits.get();

                of(&limits)
                    .as_ref()
                    .map_or(f32::NAN, |limit| limit.get(&environment))
            })
        };
        let options = FrameOptions::default()
            .min_width(limit(|limits| &limits.min))
            .max_width(limit(|limits| &limits.max));

        // Side by side, each is as wide as it would like to be, and one below the other they take the width of the bar.
        body.frame_with(|_| {
            if self.placement.is_horizontal() {
                options.width(Length::Ideal)
            } else {
                options
            }
        })
    }

    /// The number of the selected tab. A tracked read.
    pub(super) fn chosen(&self) -> Option<u64> {
        self.chosen.get().and_then(|chosen| chosen.get())
    }

    /// The selected tab, and reads what changes when the tab does. A tracked read.
    pub(super) fn chosen_tab(&self) -> Option<Rc<BarTab>> {
        self.version.get();

        let chosen = self.chosen()?;

        self.tab(chosen)
    }

    fn tab(&self, id: u64) -> Option<Rc<BarTab>> {
        self.tabs.borrow().iter().find(|tab| tab.id == id).cloned()
    }

    /// Whether a tab with `target` can be in the bar: its value must be like those of the selection.
    pub(super) fn takes(&self, target: &TabTarget) -> bool {
        let TabTarget::Value(value) = target else {
            return true;
        };

        self.selection
            .borrow()
            .as_ref()
            .is_some_and(|selection| (selection.takes)(value))
    }

    pub(super) fn add(&self, tab: Rc<BarTab>) {
        self.tabs.borrow_mut().push(tab);
        self.changed();
    }

    pub(super) fn remove(&self, id: u64) {
        let gone = self.tab(id).and_then(|tab| tab.control.get());

        self.tabs.borrow_mut().retain(|tab| tab.id != id);
        self.changed();
        self.pass_focus_on(gone);
    }

    /// Gives focus to the tab beside the one whose control is `gone`, if that was closed while it had focus.
    fn pass_focus_on(&self, gone: Option<ElementId>) {
        let next = self
            .lane
            .borrow_mut()
            .closing
            .take_if(|(closing, _)| Some(*closing) == gone)
            .map(|(_, next)| next);

        if next.is_some()
            && let Some(focus) = self.focus_manager()
            && focus.focused().is_none_or(|focused| Some(focused) == gone)
        {
            focus.focus(next, true, true);
        }
    }

    /// Says that a tab came, went or changed.
    pub(super) fn changed(&self) {
        // The bar may have ended before the tabs in it.
        if self.version.is_alive() {
            self.version.set(self.version.peek() + 1);
        }
    }

    pub(super) fn select(&self, tab: &BarTab) {
        let target = tab.target.borrow().clone();

        match target {
            TabTarget::Value(value) => {
                let selection = self.selection.borrow().clone();

                if let Some(selection) = selection {
                    (selection.set)(&value);
                }
            }
            TabTarget::Route(target) => {
                let navigator = self.navigator.borrow().clone();
                // At the route of the selected tab there may be more in the query, which stays. A page below the route
                // goes back up to it, and a tab that names more of the URL gives way to one that names less.
                let is_there = untrack(|| {
                    navigator.current_url() == target.url
                        || self.chosen() == Some(tab.id) && target.is_active(&navigator)
                });

                if !is_there {
                    target.go(&navigator);
                }
            }
        }
    }

    /// Does what closes the tab. If the tab has focus, the one next to it is to have it once the tab is gone.
    pub(super) fn close(&self, tab: &BarTab) {
        let Some(close) = tab.on_close.borrow().clone() else {
            return;
        };

        self.lane.borrow_mut().closing = self.focus_after(tab);
        close();
    }

    /// The control of `tab`, which has focus, and that of the tab after it, or before it where there is none.
    fn focus_after(&self, tab: &BarTab) -> Option<(ElementId, ElementId)> {
        let closing = tab.control.get()?;

        if self.focus_manager()?.focused() != Some(closing) {
            return None;
        }

        // The tab is not among those that can be reached while it handles what closes it.
        let reachable = self.reachable_tabs();
        let order = self.lane.borrow().order.clone();
        let at = order.iter().position(|id| *id == tab.id)?;
        let (before, after) = order.split_at(at);
        let next = after.iter().chain(before.iter().rev()).find_map(|id| {
            reachable
                .iter()
                .find(|other| other.id == *id && *id != tab.id)
        })?;

        Some((closing, next.control.get()?))
    }

    fn focus_manager(&self) -> Option<FocusManager> {
        let context = self.lane.borrow().context.clone()?;

        untrack(|| context.environment().get::<FocusKey>())
    }

    /// The tabs that can have focus, in the order they are laid out in.
    fn reachable_tabs(&self) -> Vec<Rc<BarTab>> {
        let (order, tree) = {
            let lane = self.lane.borrow();
            let Some(context) = &lane.context else {
                return Vec::new();
            };

            (lane.order.clone(), context.tree().clone())
        };

        order
            .into_iter()
            .filter_map(|id| self.tab(id))
            .filter(|tab| {
                tab.control
                    .get()
                    .is_some_and(|control| can_have_focus(&tree, control))
            })
            .collect()
    }

    /// Moves from the tab in focus to another with the arrows along the bar, Home and End, and selects it. The keys
    /// of what else is in the bar are its own.
    fn key(&self, event: &KeyEvent) -> bool {
        let modified = event.modifiers.control || event.modifiers.alt || event.modifiers.super_key;

        if event.kind != KeyKind::Down || modified {
            return false;
        }

        let Some(focus) = self.focus_manager() else {
            return false;
        };
        let focused = focus.focused();
        let tabs = self.reachable_tabs();
        let Some(at) = tabs
            .iter()
            .position(|tab| focused.is_some() && tab.control.get() == focused)
        else {
            return false;
        };
        let next = match (self.placement.is_horizontal(), event.key) {
            (true, Key::Right) | (false, Key::Down) => (at + 1) % tabs.len(),
            (true, Key::Left) | (false, Key::Up) => (at + tabs.len() - 1) % tabs.len(),
            (_, Key::Home) => 0,
            (_, Key::End) => tabs.len() - 1,
            _ => return false,
        };
        let next = &tabs[next];

        self.select(next);

        // A selection that does not take the value leaves focus where it is.
        if untrack(|| self.chosen()) == Some(next.id) {
            focus.focus(next.control.get(), true, true);
        }

        true
    }

    /// Takes what a view of this bar says now.
    pub(super) fn update(
        &self,
        selection: Option<TabSelection>,
        items: &[View],
        spacing: f32,
        limits: &TabLimits,
        environment: &EnvironmentValues,
    ) {
        batch(|| {
            // Told as a change in any case: a limit can be read from the environment, which does not say what changed in
            // it.
            self.limits
                .update(|before| *before = (limits.clone(), environment.clone()));

            *self.selection.borrow_mut() = selection;
            *self.navigator.borrow_mut() = untrack(|| environment.get::<RouterKey>());
            self.changed();

            self.update_context(environment);
            self.fill(items);

            if self.spacing.replace(spacing) != spacing {
                self.with_lane(|lane, context| context.tree().invalidate_layout(lane));
            }
        });
    }

    /// Runs `f` with the element of the lane and what is lowered into it, if the lane is mounted.
    fn with_lane<R>(&self, f: impl FnOnce(ElementId, &LowerContext) -> R) -> Option<R> {
        let (element, context) = {
            let lane = self.lane.borrow();

            (lane.element?, lane.context.clone()?)
        };

        Some(f(element, &context))
    }

    /// Has what is in the lane be in `environment`, with what the bar and its style set around the lane.
    fn update_context(&self, environment: &EnvironmentValues) {
        let before = self.environment.replace(environment.clone());
        let next = self.with_lane(|_, context| {
            context.with_environment(context.environment().moved(&before, environment))
        });

        if next.is_some() {
            self.lane.borrow_mut().context = next;
        }
    }

    /// Makes the lane hold `views`. The elements of those that it held are kept: a tab is known by its value or route, and
    /// what else is there by its place among the others that are not tabs.
    fn fill(&self, views: &[View]) {
        self.with_lane(|lane, context| {
            let tree = context.tree();
            let mut before: Vec<Option<LaneItem>> =
                std::mem::take(&mut self.lane.borrow_mut().items)
                    .into_iter()
                    .map(Some)
                    .collect();
            let mut items = Vec::with_capacity(views.len());

            for view in views {
                let kept = before
                    .iter_mut()
                    .find(|item| {
                        item.as_ref()
                            .is_some_and(|item| tab_key(&item.view) == tab_key(view))
                    })
                    .and_then(Option::take);
                let element = match kept {
                    Some(item) => update_item(&item, view, lane, context),
                    None => {
                        let element = view.lower_owned(context);

                        tree.attach(lane, element);

                        element
                    }
                };

                items.push(LaneItem {
                    view: view.clone(),
                    element,
                });
            }

            for gone in before.into_iter().flatten() {
                tree.end_subtree_scopes(gone.element);
                tree.remove(gone.element);
            }

            let order: Vec<ElementId> = items.iter().map(|item| item.element).collect();

            if tree.children(lane) != order {
                tree.set_child_order(lane, &order);
                tree.invalidate_layout(lane);
            }

            self.lane.borrow_mut().items = items;
        });
    }

    /// Brings the selected tab into sight, once the lane is laid out, where it is another one or has another place.
    fn settle(&self) {
        let chosen = untrack(|| self.chosen());
        let Some((lane_id, tree)) =
            self.with_lane(|element, context| (element, context.tree().clone()))
        else {
            return;
        };
        let reveal = {
            let mut lane = self.lane.borrow_mut();
            let seen = chosen.and_then(|id| {
                let at = lane.order.iter().position(|tab| *tab == id)?;

                Some((id, at))
            });
            let moved = std::mem::replace(&mut lane.seen, seen) != seen;

            lane.reveal.take().or(moved.then_some(Reveal::Animated))
        };
        let control = chosen
            .and_then(|id| self.tab(id))
            .and_then(|tab| tab.control.get());

        if let (Some(reveal), Some(control)) = (reveal, control) {
            self.reveal(reveal, control, lane_id, &tree);
        }
    }

    fn reveal(&self, reveal: Reveal, control: ElementId, lane: ElementId, tree: &TreeRef) {
        let Some(scroll) = find_scroll_ancestor(tree, lane) else {
            return;
        };

        if reveal == Reveal::Animated {
            tree.reveal_in(scroll, control);

            return;
        }

        let (Some(tab), Some(viewport)) = (tree.frame(control), tree.frame(scroll)) else {
            return;
        };
        let current = untrack(|| self.scroll.offset());
        let target = reveal_offset(self.placement.is_horizontal(), tab, viewport, current);

        if target != current {
            self.scroll.scroll_to_offset(target, false);
        }
    }
}

/// What tells the tab that `view` is from others, if it is one itself and not a view around one.
fn tab_key(view: &View) -> Option<TabValue> {
    view.downcast_node::<TabItemNode>()
        .and_then(TabItemNode::key)
}

/// Makes the element of `item` show `view`, or puts another in its place, and returns the one that is there.
fn update_item(item: &LaneItem, view: &View, lane: ElementId, context: &LowerContext) -> ElementId {
    let tree = context.tree();
    let outcome = tree.with_owned_scope(item.element, || {
        view.update_outcome(&item.view, item.element, 0, context)
    });

    match outcome {
        UpdateOutcome::Updated => item.element,
        UpdateOutcome::Replaced(made) => {
            tree.replace_child_and_keep_scope(lane, item.element, made);

            made
        }
        UpdateOutcome::Failed => {
            let made = view.lower_owned(context);

            tree.replace_child(lane, item.element, made);

            made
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

/// Where to scroll from `current` for `tab` to be in sight.
fn reveal_offset(horizontal: bool, tab: Rect, viewport: Rect, current: Point) -> Point {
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
        target.x = fit(tab.x - viewport.x, tab.width, viewport.width, current.x);
    } else {
        target.y = fit(tab.y - viewport.y, tab.height, viewport.height, current.y);
    }

    target
}

/// A bar of tabs over a selection.
///
/// Its block holds any views in any order: [`TabItem`](super::TabItem)s, a `ForEach` of them, and buttons, spacers or
/// fields among them. The bar is as long as what is in it until it is out of room, and scrolls then; a spacer in it
/// makes it as long as it is offered, and [`fit`](Self::fit) says otherwise. The arrows, Home and End go from tab to
/// tab. How the tabs look is the [`TabStyle`]'s.
///
/// ```ignore
/// TabBar(open, spacing: 4) {
///     ForEach(docs, id: |doc| doc.id) { doc in
///         TabItem(doc.id, on_close: { let id = doc.id; move || close(id) }) { Text(doc.title.clone()) }
///     }
///     Button("+", new_doc)
/// }
/// ```
///
/// A bar without a selection is for tabs that are pages of a router, over the [`Slot`](crate::Slot) that shows them.
/// The selected tab is the one whose route is the closest to the current page: the page itself, or one above it.
///
/// ```ignore
/// TabBar {
///     TabItem(to: AppRoute::Overview { id }) { Text("Overview") }
///     TabItem(to: AppRoute::Tasks { id }) { Text("Tasks") }
/// }
/// ```
pub struct TabBar<T: 'static = ()> {
    selection: Option<Binding<T>>,
    placement: TabPlacement,
    spacing: f32,
    limits: TabLimits,
    fit: ScrollFit,
    items: Vec<View>,
    style: Option<AnyTabStyle>,
}

impl TabBar<()> {
    /// A bar of tabs that go to routes ([`TabItem::to`](super::TabItem::to)).
    pub fn of_routes() -> Self {
        Self::with_selection(None)
    }
}

#[crate::dot_helpers]
impl<T: PartialEq + Clone + 'static> TabBar<T> {
    pub fn new(selection: impl IntoBinding<T>) -> Self {
        Self::with_selection(Some(selection.into_binding()))
    }

    fn with_selection(selection: Option<Binding<T>>) -> Self {
        Self {
            selection,
            placement: TabPlacement::Top,
            spacing: DEFAULT_TAB_SPACING,
            limits: TabLimits::default(),
            fit: ScrollFit::Hug,
            items: Vec::new(),
            style: None,
        }
    }

    /// The side of the content that the bar is on: tabs are side by side at the top and the bottom, and one below
    /// the other at the sides.
    pub fn placement(mut self, placement: impl Into<TabPlacement>) -> Self {
        self.placement = placement.into();

        self
    }

    /// The gap between what is in the bar.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.spacing = spacing.to_f32();

        self
    }

    /// No tab is less wide than this; its label is in the middle of what is over.
    pub fn min_tab_width(mut self, width: impl IntoProp<f32>) -> Self {
        self.limits.min = Some(width.into_prop());

        self
    }

    /// No tab is wider than this; a label that does not fit is cut off with an ellipsis.
    pub fn max_tab_width(mut self, width: impl IntoProp<f32>) -> Self {
        self.limits.max = Some(width.into_prop());

        self
    }

    /// How the bar and what is in it share the room along it. By default ([`ScrollFit::Hug`]) it is only as long as
    /// what is in it; with [`ScrollFit::Fill`] it takes all that it is offered, also without a spacer.
    pub fn fit(mut self, fit: impl Into<ScrollFit>) -> Self {
        self.fit = fit.into();

        self
    }

    /// Appends a view: a tab, or anything that goes among them.
    pub fn item(mut self, item: impl IntoView) -> Self {
        self.items.push(item.into_view());

        self
    }

    /// Appends views: tabs, and anything that goes among them.
    pub fn items(mut self, items: impl IntoIterator<Item = View>) -> Self {
        self.items.extend(items);

        self
    }

    /// Overrides the style of the tabs and their bar.
    pub fn style(mut self, style: impl TabStyle) -> Self {
        self.style = Some(AnyTabStyle::new(style));

        self
    }
}

impl<T: PartialEq + Clone + 'static> IntoView for TabBar<T> {
    fn into_view(self) -> View {
        View::new(TabBarNode {
            selection: self.selection.map(TabSelection::of),
            placement: self.placement,
            spacing: self.spacing,
            limits: self.limits,
            fit: self.fit,
            items: self.items,
            style: self.style,
        })
    }
}

impl<T: PartialEq + Clone + 'static> BasicView for TabBar<T> {}

struct TabBarNode {
    selection: Option<TabSelection>,
    placement: TabPlacement,
    spacing: f32,
    limits: TabLimits,
    fit: ScrollFit,
    items: Vec<View>,
    style: Option<AnyTabStyle>,
}

impl ViewNode for TabBarNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<TabStyleKey>()));
        let bar = Bar::new(
            self.selection.clone(),
            self.placement,
            self.spacing,
            self.limits.clone(),
            style,
            false,
            context.environment(),
        );
        let id = bar_view(&bar, self.items.clone(), self.fit).lower(context);

        context.tree().keep_binding(id, "tab_bar", bar);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let same_kind = old
            .as_any()
            .and_then(|old| old.downcast_ref::<TabBarNode>())
            .is_some_and(|old| {
                old.placement == self.placement
                    && old.fit == self.fit
                    && old.limits.like(&self.limits)
            });

        if !same_kind {
            return false;
        }

        let Some(bar) = context
            .tree()
            .binding(id, "tab_bar")
            .and_then(|bar| bar.downcast::<Bar>().ok())
        else {
            return false;
        };

        bar.update(
            self.selection.clone(),
            &self.items,
            self.spacing,
            &self.limits,
            context.environment(),
        );

        true
    }
}

/// What a bar looks like: the lane with `items`, which scrolls, in what the style puts around it.
pub(super) fn bar_view(bar: &Rc<Bar>, items: Vec<View>, fit: ScrollFit) -> View {
    let horizontal = bar.placement.is_horizontal();
    let axes = if horizontal {
        ScrollAxes::Horizontal
    } else {
        ScrollAxes::Vertical
    };
    let keys = bar.clone();
    // The keys are handled inside the scroll view, which would scroll with them.
    let lane = View::new(LaneNode {
        bar: bar.clone(),
        items,
    })
    .on_key(move |event| keys.key(event));
    let tabs = ScrollView::new(lane)
        .axes(axes)
        .position(bar.scroll.clone())
        .fit(fit)
        .layout_modifier(AcrossBar { horizontal });

    bar.style
        .0
        .make_bar(TabBarConfiguration::new(tabs, bar.clone()))
}

/// Gives a bar the thickness that what is in it needs, and no more than it is offered.
#[derive(Debug, Clone, Copy, PartialEq)]
struct AcrossBar {
    horizontal: bool,
}

impl LayoutModifier for AcrossBar {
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
            let along = ProposedSize {
                width: proposal.width,
                height: None,
            };

            return content.size_that_fits(layout, along);
        }

        let along = ProposedSize {
            width: None,
            height: proposal.height,
        };
        let mut size = content.size_that_fits(layout, along);

        if let Some(limit) = proposal.width.filter(|width| width.is_finite()) {
            size.width = size.width.min(limit.max(0.0));
        }

        size
    }

    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        _proposal: ProposedSize,
        content: LayoutChild,
    ) {
        let whole = ProposedSize {
            width: Some(bounds.width.max(0.0)),
            height: Some(bounds.height.max(0.0)),
        };

        content.place(layout, Point::new(bounds.x, bounds.y), whole);
    }
}

struct LaneNode {
    bar: Rc<Bar>,
    items: Vec<View>,
}

impl ViewNode for LaneNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let bar = &self.bar;
        let id = context.tree().insert(LaneElement { bar: bar.clone() });
        let mut inside = context.environment().clone();

        inside.set::<TabBarKey>(Some(bar.clone()));

        let axis = if bar.placement.is_horizontal() {
            Axis::Horizontal
        } else {
            Axis::Vertical
        };

        *bar.lane.borrow_mut() = Lane {
            element: Some(id),
            context: Some(
                context
                    .with_environment(inside)
                    .with_spacer_axis(Some(axis))
                    .with_rows(None),
            ),
            reveal: Some(Reveal::Immediate),
            ..Lane::default()
        };

        watch_owned_children(context, id);
        batch(|| bar.fill(&self.items));

        let settling = bar.clone();

        context
            .tree()
            .register_sync(id, Rc::new(move || settling.settle()));

        // The bar holds the context, which holds the bar.
        let ending = bar.clone();

        on_scope_end(move || drop(ending.lane.take()));

        let following = bar.clone();
        let tree = context.tree().clone();

        effect(move || {
            let chosen = following.chosen();
            let ready = {
                let mut lane = following.lane.borrow_mut();

                if !lane.laid_out || lane.seen.map(|(id, _)| id) == chosen {
                    return;
                }

                lane.reveal = Some(Reveal::Animated);

                !tree.needs_arrange(id)
            };

            if ready {
                following.settle();
            } else {
                tree.request_sync(id);
            }
        });

        id
    }
}

struct LaneElement {
    bar: Rc<Bar>,
}

impl LaneElement {
    fn children(layout: &Layout<'_>, id: ElementId) -> Vec<LayoutChild> {
        layout
            .layout_children(id)
            .into_iter()
            .map(LayoutChild::new)
            .collect()
    }

    fn row(&self) -> HStackLayout {
        HStackLayout {
            alignment: VerticalAlignment::Center,
            spacing: Some(self.bar.spacing.get()),
        }
    }

    fn column(&self) -> VStackLayout {
        VStackLayout {
            alignment: HorizontalAlignment::Leading,
            spacing: Some(self.bar.spacing.get()),
        }
    }

    /// Notes the order the tabs are in, and whether it is another than before.
    fn note_order(&self, layout: &Layout<'_>, id: ElementId) -> bool {
        let controls: Vec<(ElementId, u64)> = self
            .bar
            .tabs
            .borrow()
            .iter()
            .filter_map(|tab| Some((tab.control.get()?, tab.id)))
            .collect();
        let mut order = Vec::with_capacity(controls.len());
        let mut inside = vec![id];

        while let Some(element) = inside.pop() {
            match controls.iter().find(|(control, _)| *control == element) {
                Some((_, tab)) => order.push(*tab),
                None => inside.extend(layout.layout_children(element).into_iter().rev()),
            }
        }

        let mut lane = self.bar.lane.borrow_mut();
        let changed = lane.order != order;

        lane.order = order;

        changed
    }
}

impl ElementKind for LaneElement {
    fn name(&self) -> &'static str {
        "TabStrip"
    }

    /// Tabs one below the other are as wide as the widest, so that what is drawn of them lines up.
    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let children = Self::children(layout, id);

        if self.bar.placement.is_horizontal() {
            return self.row().size_that_fits(layout, proposal, &children);
        }

        let widest = children
            .iter()
            .map(|child| child.size_that_fits(layout, ProposedSize::default()).width)
            .fold(0.0, f32::max);
        let width = proposal
            .width
            .filter(|width| width.is_finite())
            .map_or(widest, |limit| widest.min(limit.max(0.0)));
        let proposal = ProposedSize {
            width: Some(width),
            height: proposal.height,
        };
        let size = self.column().size_that_fits(layout, proposal, &children);

        Size::new(width, size.height)
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        let children = Self::children(layout, id);

        if self.bar.placement.is_horizontal() {
            self.row()
                .place_children(layout, bounds, proposal, &children);
        } else {
            let proposal = ProposedSize {
                width: Some(bounds.width.max(0.0)),
                height: proposal.height,
            };

            self.column()
                .place_children(layout, bounds, proposal, &children);
        }

        let reordered = self.note_order(layout, id);
        let first = {
            let mut lane = self.bar.lane.borrow_mut();

            !std::mem::replace(&mut lane.laid_out, true)
        };

        if first || reordered {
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
