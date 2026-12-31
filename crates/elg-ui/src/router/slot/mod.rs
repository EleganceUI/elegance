//! [`Slot`]: the outlet placed inside route layouts where the next layout layer or leaf route
//! renders. It keeps the pages that Back returns to alive, moves between pages, and follows a
//! swipe back.

mod pages;
mod room;
mod stage;
mod swipe;

pub(crate) use pages::Presence;

use crate::DisabledKey;
use crate::environment::prop::Prop;
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::event_element::handler_ref;
use crate::events::target::EventBinding;
use crate::ext::BasicView;
use crate::router::navigator::{NavigationDirection, RouterKey};
use crate::router::routable::LayoutLayer;
use crate::router::url_path::UrlPath;
use crate::tree::{Change, ElementId};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::{Animation, Transition};
use elg_reactive::{State, on_scope_end, start_effect, untrack};
use pages::{SlotShared, end_pages, reconcile};
use stage::{SharedStage, SlotElement, finish, look_around};
use std::rc::Rc;
use swipe::SwipeHandler;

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
    pub url: UrlPath,
    pub title: Option<String>,
    /// The place of the route among the entries of the history.
    pub position: usize,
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
            url: UrlPath::root(),
            title: None,
            position: 0,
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

/// What the pages of a router do besides showing the route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PageBehavior {
    /// How many pages each slot keeps alive for Back.
    pub keep: usize,
    pub swipe_back: bool,
}

/// What the slot below shows, provided through [`RouterOutletKey`]: by the [`Router`](crate::Router) to its root slot,
/// and by the page that a slot shows to the slot inside it. A page that is covered is told nothing new.
#[derive(Clone)]
pub(crate) struct RouterOutlet {
    pub resolved: State<ResolvedSnapshot>,
    pub behavior: PageBehavior,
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

/// How the pages of a [`Slot`] change once.
pub(super) struct PageChange {
    /// What the pages do that have no transition of their own.
    pub transition: Transition,
    /// The page on top slides over the one below, across all that is free around the slot, and not only as
    /// [`Transition::page_slide`] has it: the pages stay in place for their transition.
    pub slides: bool,
    /// The animation where neither the slot nor `with_animation` says one.
    pub animation: Option<Animation>,
}

impl SlotTransition {
    pub(super) fn resolve(&self, direction: NavigationDirection) -> PageChange {
        let slide = Transition::page_slide();
        let transition = match self {
            Self::None => Transition::identity(),
            Self::Directional(transition) => match direction {
                NavigationDirection::Forward => *transition,
                NavigationDirection::Back => transition.reversed(),
                NavigationDirection::Replace => Transition::identity(),
            },
            Self::Custom(builder) => builder(direction),
        };
        let slides = match direction {
            NavigationDirection::Back => transition == slide.reversed(),
            NavigationDirection::Forward | NavigationDirection::Replace => transition == slide,
        };
        let is_for_pages = slides || matches!(self, Self::Directional(own) if *own == slide);

        PageChange {
            transition: if slides {
                Transition::identity()
            } else {
                transition
            },
            slides,
            animation: is_for_pages.then(|| Animation::smooth(0.35)),
        }
    }
}

/// Placeholder rendered inside a route layout where the next layout layer or active leaf route
/// mounts.
///
/// Ancestor layouts remain mounted while sibling child routes swap inside their `Slot()`,
/// preserving parent `State`, scroll offsets, and animations.
///
/// So do the pages that Back returns to, as many as [`Router::keep_pages`](crate::Router::keep_pages) says: they are
/// covered, which is not drawn, takes no input and focus, and is not there for a screen reader. A swipe of two fingers
/// to the right shows the one below and goes back to it.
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
    /// With `.page_slide` a page slides in from the trailing edge over the one before, which moves a little and dims, and
    /// back out on [`NavigationDirection::Back`]. A page with a `.transition(...)` of its own comes in over the one
    /// before and goes out as that says. Under reduced motion such pages change at once.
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

impl ViewNode for Slot {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment();
        let (depth, outlet, navigator) = untrack(|| {
            (
                environment.get::<RouterDepthKey>(),
                environment.get::<RouterOutletKey>(),
                environment.get::<RouterKey>(),
            )
        });
        let tree = context.tree().clone();
        let stage = SharedStage::default();
        let swipes = outlet
            .as_ref()
            .is_some_and(|outlet| outlet.behavior.swipe_back);
        let handler = SwipeHandler::new(stage.clone(), navigator, tree.downgrade());
        let place = handler.place();
        let binding = swipes.then(|| EventBinding {
            handler: handler_ref(handler),
            enabled: true,
            filtered: false,
            environment: environment.clone(),
        });
        let holder = tree.insert(SlotElement {
            stage: stage.clone(),
            binding,
            catch_bounds: self.catch_bounds,
        });

        place.set(Some(holder));
        bind_look(context, holder);

        let (finishing, weak) = (stage.clone(), tree.downgrade());

        tree.register_sync(
            holder,
            Rc::new(move || {
                if let Some(tree) = weak.upgrade() {
                    finish(&tree, holder, &finishing);
                }
            }),
        );

        let (resizing, weak) = (stage.clone(), tree.downgrade());

        tree.register_frame_tick(
            holder,
            Rc::new(move |_| {
                if resizing.borrow().takes_new_size()
                    && let Some(tree) = weak.upgrade()
                {
                    tree.invalidate_layout(holder);
                }

                false
            }),
        );

        if swipes {
            let (looking, weak) = (stage.clone(), tree.downgrade());

            tree.register_after_paint(
                holder,
                Rc::new(move || {
                    if let Some(tree) = weak.upgrade() {
                        look_around(&tree, holder, &looking);
                    }
                }),
            );
        }

        let shared = Rc::new(SlotShared::new(self, context, depth, stage, outlet.clone()));

        tree.keep_binding(holder, "slot", shared.clone());

        if let Some(outlet) = outlet {
            let shared = shared.clone();

            // Before the other effects: a page that is left is covered by the time those in it run.
            let follow = move || {
                let resolved = outlet.resolved.get();

                untrack(|| reconcile(&tree, holder, &shared, &resolved.0, false));
            };

            start_effect(follow, true);
        }

        on_scope_end(move || end_pages(&shared));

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

        if !context.rebind::<SlotElement, bool>(id, "enabled", enabled_prop()) {
            return false;
        }

        context
            .tree()
            .with_kind_mut(id, |element: &mut SlotElement| {
                if let Some(binding) = &mut element.binding {
                    binding.environment = context.environment().clone();
                }
            });
        shared.update(self, context);

        if let Some(outlet) = &shared.outlet {
            let resolved = untrack(|| outlet.resolved.peek());

            reconcile(context.tree(), id, &shared, &resolved.0, true);
        }

        true
    }
}

/// Whether the slot takes swipes, as far as its environment says.
fn enabled_prop() -> Prop<bool> {
    Prop::from_environment(|environment: &EnvironmentValues| !environment.get::<DisabledKey>())
}

/// What the slot takes from its environment.
fn bind_look(context: &LowerContext, holder: ElementId) {
    context.bind_as(
        holder,
        "enabled",
        enabled_prop(),
        |element: &mut SlotElement, enabled| {
            if let Some(binding) = &mut element.binding {
                binding.enabled = enabled;
            }

            Change::None
        },
    );
}
