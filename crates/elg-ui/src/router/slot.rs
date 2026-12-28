//! [`Slot`]: the outlet placed inside route layouts where the next layout layer or leaf route
//! renders, with per-slot direction-aware transitions and in-place reconciliation.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::ext::BasicView;
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::router::navigator::NavigationDirection;
use crate::router::routable::LayoutLayer;
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::transition::ExitingChildren;
use crate::view::update::UpdateOutcome;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::{Animation, Transition, current_animation};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{Scope, State, effect, on_scope_end, untrack};
use std::cell::RefCell;
use std::rc::Rc;

/// Snapshot of the currently resolved route produced by [`Router`](crate::Router) and consumed by
/// every [`Slot`] at its layout depth.
pub(crate) struct ResolvedRoute {
    pub generation: u64,
    pub layers: Vec<LayoutLayer>,
    pub leaf_identity: String,
    pub leaf_view: View,
    pub direction: NavigationDirection,
    /// Query-only or hash-only update on the same path: never animate.
    pub in_place_only: bool,
}

impl Default for ResolvedRoute {
    fn default() -> Self {
        Self {
            generation: 0,
            layers: Vec::new(),
            leaf_identity: String::new(),
            leaf_view: View::empty(),
            direction: NavigationDirection::Replace,
            in_place_only: true,
        }
    }
}

/// Pointer-equality wrapper around `Rc<ResolvedRoute>` so it can be stored in reactive `State`.
#[derive(Clone, Default)]
pub(crate) struct ResolvedSnapshot(pub Rc<ResolvedRoute>);

impl PartialEq for ResolvedSnapshot {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Shared reactive outlet provided by [`Router`](crate::Router) through [`RouterOutletKey`].
#[derive(Clone)]
pub(crate) struct RouterOutlet {
    pub resolved: State<ResolvedSnapshot>,
}

pub(crate) struct RouterOutletKey;

impl EnvironmentKey for RouterOutletKey {
    type Value = Option<RouterOutlet>;

    const NAME: &'static str = "elg.router.outlet";

    fn default_value(_: &EnvironmentValues) -> Option<RouterOutlet> {
        None
    }
}

pub(crate) struct RouterDepthKey;

impl EnvironmentKey for RouterDepthKey {
    type Value = usize;

    const NAME: &'static str = "elg.router.depth";

    fn default_value(_: &EnvironmentValues) -> usize {
        0
    }
}

/// How a [`Slot`] resolves a [`Transition`] for a given [`NavigationDirection`].
#[derive(Clone, Default)]
pub(crate) enum SlotTransition {
    /// No default slot transition (per-view `.transition(...)` overrides still apply).
    #[default]
    None,
    /// Uses `transition` on `Forward`, `transition.reversed()` on `Back`, and
    /// `Transition::identity()` on `Replace` so in-place replacements do not spuriously slide.
    Directional(Transition),
    /// Custom direction-aware transition builder `|dir: NavigationDirection| -> Transition`.
    Custom(Rc<dyn Fn(NavigationDirection) -> Transition>),
}

impl SlotTransition {
    pub(crate) fn resolve(&self, direction: NavigationDirection) -> Transition {
        match self {
            Self::None => Transition::identity(),
            Self::Directional(transition) => match direction {
                NavigationDirection::Forward => *transition,
                NavigationDirection::Back => transition.reversed(),
                NavigationDirection::Replace => Transition::identity(),
            },
            Self::Custom(builder) => builder(direction),
        }
    }

    pub(crate) fn is_configured(&self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Placeholder rendered inside a route layout where the next layout layer or active leaf route
/// mounts.
///
/// Ancestor layouts remain mounted while sibling child routes swap inside their `Slot()`,
/// preserving parent `State`, scroll offsets, and animations.
#[derive(Clone, Default)]
pub struct Slot {
    pub(crate) transition: SlotTransition,
    pub(crate) animation: Option<Animation>,
    pub(crate) catch_bounds: bool,
}

#[crate::dot_helpers]
impl Slot {
    /// Creates a route outlet with no default transition (views swap immediately unless a view
    /// sets `.transition(...)` inside `with_animation(...)`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the default [`Transition`] for routes swapping inside this slot.
    ///
    /// Directional transitions automatically reverse on [`NavigationDirection::Back`] and stay in
    /// place on [`NavigationDirection::Replace`]. Per-view `.transition(...)` overrides always
    /// take precedence.
    pub fn transition(mut self, transition: impl Into<Transition>) -> Self {
        self.transition = SlotTransition::Directional(transition.into());

        self
    }

    /// Sets a direction-aware transition builder called with [`NavigationDirection`] on each swap.
    pub fn transition_for(
        mut self,
        builder: impl Fn(NavigationDirection) -> Transition + 'static,
    ) -> Self {
        self.transition = SlotTransition::Custom(Rc::new(builder));

        self
    }

    /// Sets the default [`Animation`] used when routes swap inside this slot (overridden by an
    /// active `with_animation(...)` transaction).
    pub fn animation(mut self, animation: impl Into<Animation>) -> Self {
        self.animation = Some(animation.into());

        self
    }
}

impl IntoView for Slot {
    fn into_view(self) -> View {
        View::new(self)
    }
}

impl BasicView for Slot {}

#[derive(Default)]
struct Shown {
    key: Option<String>,
    generation: u64,
    scope: Option<Scope>,
    /// Direct child of `SlotElement` (either the lowered element or a slot-added `TransitionElement`).
    element: Option<ElementId>,
    /// The element returned by `view.lower(...)` before slot transition wrapping.
    lowered: Option<ElementId>,
    /// Whether `Slot` wrapped `lowered` in its own `TransitionElement` (false when the view had
    /// its own `.transition(...)` override).
    slot_managed_transition: bool,
    view: View,
    exiting: ExitingChildren,
}

struct SlotShared {
    depth: usize,
    transition: RefCell<SlotTransition>,
    animation: RefCell<Option<Animation>>,
    context: RefCell<LowerContext>,
    shown: Rc<RefCell<Shown>>,
    outlet: Option<RouterOutlet>,
}

impl ViewNode for Slot {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let env = context.environment();
        let depth = untrack(|| env.get::<RouterDepthKey>());
        let outlet = untrack(|| env.get::<RouterOutletKey>());

        let shown: Rc<RefCell<Shown>> = Rc::default();
        let exiting = shown.borrow().exiting.clone();
        let holder = context.tree().insert(SlotElement {
            exiting: exiting.clone(),
            catch_bounds: self.catch_bounds,
        });

        exiting.register_sync(context.tree(), holder);

        let shared = Rc::new(SlotShared {
            depth,
            transition: RefCell::new(self.transition.clone()),
            animation: RefCell::new(self.animation.clone()),
            context: RefCell::new(context.clone()),
            shown: shown.clone(),
            outlet: outlet.clone(),
        });

        context.tree().keep_binding(holder, "slot", shared.clone());

        if let Some(outlet) = outlet {
            let tree = context.tree().clone();
            let shared_effect = shared.clone();

            effect(move || {
                let resolved = outlet.resolved.get();

                untrack(|| {
                    reconcile(&tree, holder, &shared_effect, &resolved.0, false);
                });
            });
        }

        on_scope_end(move || {
            let scope = shown.borrow_mut().scope.take();
            drop(scope);
        });

        holder
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        if old
            .as_any()
            .and_then(|o| o.downcast_ref::<Slot>())
            .is_none()
        {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "slot")
            .and_then(|entry| entry.downcast::<SlotShared>().ok())
        else {
            return false;
        };

        *shared.transition.borrow_mut() = self.transition.clone();
        *shared.animation.borrow_mut() = self.animation.clone();
        *shared.context.borrow_mut() = context.clone();

        if let Some(outlet) = &shared.outlet {
            let resolved = untrack(|| outlet.resolved.peek());

            reconcile(context.tree(), id, &shared, &resolved.0, true);
        }

        true
    }
}

fn target_for_depth(resolved: &ResolvedRoute, depth: usize) -> (String, View) {
    if let Some(layer) = resolved.layers.get(depth) {
        (format!("layout:{}", layer.id), layer.view.clone())
    } else if depth == resolved.layers.len() {
        (
            format!("leaf:{}", resolved.leaf_identity),
            resolved.leaf_view.clone(),
        )
    } else {
        ("empty".to_owned(), View::empty())
    }
}

fn child_context_for_depth(parent_ctx: &LowerContext, depth: usize) -> LowerContext {
    let mut env = parent_ctx.environment().clone();

    env.set::<RouterDepthKey>(depth + 1);

    parent_ctx.with_environment(env)
}

fn reconcile(
    tree: &TreeRef,
    holder: ElementId,
    shared: &SlotShared,
    resolved: &ResolvedRoute,
    force_update: bool,
) {
    {
        let shown = shared.shown.borrow();

        if !force_update && shown.key.is_some() && shown.generation == resolved.generation {
            return;
        }
    }

    let (target_key, target_view) = target_for_depth(resolved, shared.depth);
    let parent_ctx = shared.context.borrow().clone();
    let child_ctx = child_context_for_depth(&parent_ctx, shared.depth);

    let same_key = shared.shown.borrow().key.as_deref() == Some(target_key.as_str());

    if same_key {
        let (scope, lowered, old_element, old_view) = {
            let mut shown = shared.shown.borrow_mut();

            (
                shown.scope.take(),
                shown.lowered,
                shown.element,
                shown.view.clone(),
            )
        };

        if let (Some(scope), Some(lowered), Some(old_element)) = (scope, lowered, old_element) {
            let outcome = scope
                .run(|| untrack(|| target_view.update_outcome(&old_view, lowered, 0, &child_ctx)));

            match outcome {
                UpdateOutcome::Updated => {
                    let mut shown = shared.shown.borrow_mut();
                    shown.scope = Some(scope);
                    shown.view = target_view;
                    shown.generation = resolved.generation;
                    return;
                }
                UpdateOutcome::Replaced(made) => {
                    let replaced_element = if old_element == lowered {
                        tree.replace_child(holder, old_element, made);
                        made
                    } else if let Some(parent) = tree.parent(lowered) {
                        tree.replace_child(parent, lowered, made);
                        old_element
                    } else {
                        tree.replace_child(holder, old_element, made);
                        made
                    };

                    let mut shown = shared.shown.borrow_mut();
                    shown.scope = Some(scope);
                    shown.element = Some(replaced_element);
                    shown.lowered = Some(made);
                    shown.view = target_view;
                    shown.generation = resolved.generation;
                    return;
                }
                UpdateOutcome::Failed => {
                    // Rebuild in place without a spurious exit transition.
                    drop(scope);
                    tree.remove(old_element);

                    let next_scope = Scope::new();
                    let next_lowered = next_scope.run(|| target_view.lower(&child_ctx));
                    let user_transition = tree.is_transition(next_lowered);
                    let next_element = if user_transition {
                        next_lowered
                    } else {
                        tree.with_transition(next_lowered, Transition::identity())
                    };

                    tree.attach(holder, next_element);
                    tree.invalidate_layout(holder);

                    let mut shown = shared.shown.borrow_mut();
                    shown.scope = Some(next_scope);
                    shown.element = Some(next_element);
                    shown.lowered = Some(next_lowered);
                    shown.slot_managed_transition = !user_transition;
                    shown.view = target_view;
                    shown.generation = resolved.generation;
                    return;
                }
            }
        }
    }

    // Swapping to a different layout or leaf route (or initial mount).
    let (old_scope, old_element, old_slot_managed, first) = {
        let mut shown = shared.shown.borrow_mut();
        shown.lowered = None;

        (
            shown.scope.take(),
            shown.element.take(),
            shown.slot_managed_transition,
            shown.key.is_none(),
        )
    };

    let slot_transition = shared.transition.borrow().clone();
    let resolved_transition = slot_transition.resolve(resolved.direction);
    let slot_animation = shared.animation.borrow().clone();
    let transaction_animation = current_animation().map(|a| (*a).clone());

    // Never animate the initial mount or a query/hash-only in-place update.
    let active_animation = if first || resolved.in_place_only {
        None
    } else {
        transaction_animation.or(slot_animation)
    };

    // Dispose old reactive scope BEFORE removing elements so effects end cleanly.
    drop(old_scope);

    if let Some(old) = old_element {
        let exiting = shared.shown.borrow().exiting.clone();

        // Update slot-managed transition wrapper for the current navigation direction (for example
        // reversing slide direction on Back), while leaving per-view `.transition(...)` untouched.
        if old_slot_managed {
            tree.set_transition(old, resolved_transition);
        }

        let exit_animation = if old_slot_managed && resolved_transition == Transition::identity() {
            None
        } else {
            active_animation.as_ref()
        };

        exiting.remove_or_exit(tree, old, exit_animation, ());
    }

    let scope = Scope::new();
    let lowered = scope.run(|| target_view.lower(&child_ctx));
    let user_transition = tree.is_transition(lowered);
    let default_transition = if slot_transition.is_configured() {
        resolved_transition
    } else {
        Transition::identity()
    };
    let element = if user_transition {
        lowered
    } else {
        tree.with_transition(lowered, default_transition)
    };

    let enter_animation = if !user_transition && default_transition == Transition::identity() {
        None
    } else {
        active_animation.as_ref()
    };

    tree.attach(holder, element);
    tree.transition_in(element, enter_animation);
    tree.invalidate_layout(holder);

    let mut shown = shared.shown.borrow_mut();
    shown.key = Some(target_key);
    shown.generation = resolved.generation;
    shown.scope = Some(scope);
    shown.element = Some(element);
    shown.lowered = Some(lowered);
    shown.slot_managed_transition = !user_transition;
    shown.view = target_view;
}

struct SlotElement {
    exiting: ExitingChildren,
    catch_bounds: bool,
}

impl SlotElement {
    fn content(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout
            .children(id)
            .into_iter()
            .rfind(|child| !self.exiting.contains(*child))
    }
}

impl ElementKind for SlotElement {
    fn name(&self) -> &'static str {
        "Slot"
    }

    fn exiting_children(&self) -> Vec<ElementId> {
        self.exiting.ids()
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

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let leaving = self.exiting.ids();

        for old in &leaving {
            layout.paint(*old, list);
        }

        if let Some(content) = self.content(layout, id) {
            layout.paint(content, list);
        }

        if leaving.iter().any(|old| layout.exit_finished(*old)) {
            layout.request_sync(id);
            list.animating = true;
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
            || (self.catch_bounds && crate::events::contains(layout.frame_of(id), point))
    }
}
