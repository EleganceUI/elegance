//! A view that opens content near itself, in the layer of the window, while a binding says so.

use crate::environment::{EnvironmentScope, EnvironmentValues};
use crate::events::last_input;
use crate::ext::ModifierFn;
use crate::floating::FloatingBoundary;
use crate::floating::floating_layer::{
    ContainerLayerKey, FloatingLayer, FloatingLayerKey, InMenuKey, MenuLevelKey, NewPanel,
};
use crate::floating::opened_at::OpenedAt;
use crate::floating::opened_from::{OpenedFrom, OpenedFromKey};
use crate::floating::popup_host::{
    MovingContent, PopupExit, PopupHost, PopupHostKey, PopupRequest,
};
use crate::floating::{FloatingOptions, PopupMotion};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::tree::{ElementId, ElementKind};
use crate::view::{LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{Binding, DeferEffects, Scope, State, effect, on_scope_end, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What sort of content a floating view opens.
#[derive(Clone, Default)]
pub(crate) struct FloatingKind {
    /// Whether the pointer does not reach the content: a tooltip is only looked at.
    pub look_only: bool,
    /// The content is a menu: one deeper than the menu it is opened from, if any.
    pub menu: bool,
    /// Where in the view the content is near instead of all of it, as a menu opened at the pointer is, and a popover at
    /// a place in a text. Read as the content opens.
    pub at: Option<Rc<RefCell<Option<OpenedAt>>>>,
    /// What is typed while it is open is for the view that it is near.
    pub leaves_keys: bool,
    /// Bumped to reopen at a new `at` even while `is_presented` stays true across deferred effects.
    pub reopen: Option<State<u32>>,
    /// The motion that the style of the content has, for when the options give none.
    pub style_motion: Option<StyleMotion>,
    /// Renders full-window inside the window's floating layer (modal sheets and alerts), never in
    /// a separate OS popup window.
    pub full_window: bool,
}

impl FloatingKind {
    /// Whether focus goes to the first thing in it that takes it, as it opens now: a menu that the keys opened, and not
    /// one of a press.
    fn starts_at_first(&self) -> bool {
        self.menu && last_input::was_key()
    }
}

/// What the style of a popup says of how it comes and goes, either from the environment of its
/// view or from an explicit per-instance style override.
#[derive(Clone)]
pub(crate) enum StyleMotion {
    FromEnvironment(fn(&EnvironmentValues) -> Option<PopupMotion>),
    Fixed(Option<PopupMotion>),
}

impl StyleMotion {
    fn resolve(&self, environment: &EnvironmentValues) -> Option<PopupMotion> {
        match self {
            Self::FromEnvironment(read) => untrack(|| read(environment)),
            Self::Fixed(motion) => motion.clone(),
        }
    }
}

/// What the view knows of its content being open.
#[derive(Default)]
struct Presence {
    /// The content is shown.
    open: bool,
    /// The binding says it is, and the user has not closed it since.
    wanted: bool,
    /// The user closed it while the binding still says it is open: it stays closed until the
    /// binding goes false.
    dismissed: bool,
    /// Counts the times it opened and closed, so that a close that was meant for an earlier opening
    /// is not taken for this one.
    generation: u32,
}

/// Makes what floats, in the environment that it is shown in.
pub(crate) type FloatingContent = Rc<dyn Fn(&EnvironmentValues) -> View>;

/// What the element and the effect of a floating view share.
struct Shared {
    presence: RefCell<Presence>,
    context: RefCell<LowerContext>,
    /// Makes the content, where the environment of the view is current.
    content: RefCell<FloatingContent>,
    options: RefCell<FloatingOptions>,
    kind: RefCell<FloatingKind>,
    is_presented: Cell<Binding<bool>>,
    /// Counts the closings by the user, so that the effect that follows the binding runs after one
    /// even if the binding ignored what was written to it.
    dismissals: State<i32>,
    /// Bumped on in-place update when `is_presented` or `kind.reopen` may have changed.
    swapped: State<u64>,
    element: Cell<Option<ElementId>>,
    /// Laid out once, which is when the view has a place to be near.
    arranged: Cell<bool>,
    token: Cell<Option<u64>>,
    layer: RefCell<Option<FloatingLayer>>,
    /// Content element and view for an open in-window panel so parent updates reconcile live content in place.
    panel_content: RefCell<Option<(ElementId, View)>>,
    /// The host and the name of the popup it was asked to show, where it is in a window of its own.
    popup: RefCell<Option<(Rc<dyn PopupHost>, u64)>>,
    /// Where what it is near was last said to be, to the host.
    told: Cell<Option<Rect>>,
    /// Where in the view it was opened, if that is not near all of it.
    opened_at: RefCell<Option<OpenedAt>>,
    /// Whether what it is near was in sight since it opened.
    was_in_sight: Cell<bool>,
    /// Last seen `kind.reopen` value so a bump while open cleanly closes and reopens at the new place.
    last_reopen: Cell<Option<u32>>,
}

impl Shared {
    fn new(
        context: &LowerContext,
        is_presented: Binding<bool>,
        content: FloatingContent,
        options: FloatingOptions,
        kind: FloatingKind,
    ) -> Rc<Self> {
        Rc::new(Self {
            presence: RefCell::default(),
            context: RefCell::new(context.clone()),
            content: RefCell::new(content),
            options: RefCell::new(options),
            is_presented: Cell::new(is_presented),
            dismissals: State::new(0),
            swapped: State::new(0),
            element: Cell::new(None),
            arranged: Cell::new(false),
            token: Cell::new(None),
            layer: RefCell::new(None),
            panel_content: RefCell::new(None),
            popup: RefCell::new(None),
            told: Cell::new(None),
            opened_at: RefCell::new(None),
            was_in_sight: Cell::new(false),
            last_reopen: Cell::new(kind.reopen.map(|state| state.peek())),
            kind: RefCell::new(kind),
        })
    }

    /// Opens and closes the content near the element `id` as the binding says, until the current scope ends.
    fn follow_binding(self: &Rc<Self>, context: &LowerContext, id: ElementId) {
        // A popup in a window of its own is told where it is to be near as it moves, once what is
        // drawn is known. That is also when it can have lost what it is for.
        let watching = Rc::downgrade(self);

        context.tree().register_after_paint(
            id,
            Rc::new(move || {
                let Some(shared) = watching.upgrade() else {
                    return;
                };

                let anchor = shared.anchor_rect();

                if let Some(anchor) = anchor {
                    shared.follow(anchor);
                }

                shared.close_out_of_sight(anchor);
            }),
        );

        let (following, swapped) = (self.clone(), self.swapped);

        effect(move || {
            following.dismissals.get();
            swapped.get();

            let reopen = following.kind.borrow().reopen.map(|state| state.get());
            let presented = following.is_presented.get().get();

            untrack(|| following.set_presented(presented, reopen));
        });

        // What is shown goes with a place in the view that moves without the view being drawn again. While nothing is, the
        // place is not looked at.
        let moving = Rc::downgrade(self);
        let tree = context.tree().downgrade();

        effect(move || {
            swapped.get();

            let place = moving
                .upgrade()
                .filter(|shared| shared.is_presented.get().get())
                .and_then(|shared| shared.place_in_the_options());

            if place.is_some()
                && let Some(tree) = tree.upgrade()
            {
                tree.invalidate_paint(id);
            }
        });

        // Ends with the scope above, before the elements go: what it shows goes first.
        let shared = self.clone();

        on_scope_end(move || shared.end());
    }

    /// The binding changed. Closing is what the binding says; opening waits for the view to have a
    /// place.
    fn set_presented(self: &Rc<Self>, presented: bool, reopen: Option<u32>) {
        let reopened = self.last_reopen.replace(reopen) != reopen;
        let presented = {
            let mut presence = self.presence.borrow_mut();

            if !presented || reopened {
                // The binding caught up with the user, or a fresh reopen was requested.
                presence.dismissed = false;
            }

            let presented = presented && !presence.dismissed;

            presence.wanted = presented;

            presented
        };

        if !presented {
            self.close();
        } else if self.arranged.get() {
            if reopened && self.presence.borrow().open {
                self.close();
            }

            self.open();
        }
    }

    /// What the options say, even that there is none, and else what the style says.
    fn resolve_motion(&self, environment: &EnvironmentValues) -> Option<PopupMotion> {
        let options_motion = self.options.borrow().motion.clone();
        let style_motion = self.kind.borrow().style_motion.clone();

        options_motion
            .or_else(|| style_motion.and_then(|style| style.resolve(environment)))
            .filter(PopupMotion::animates)
    }

    /// Prepares the environment for content opened by this view, bumping `MenuLevelKey` for menus
    /// and setting `OpenedFromKey` when opening in a popup window of its own.
    fn prepare_popup_environment(&self, for_popup_window: bool) -> (EnvironmentValues, i32) {
        let context = self.context.borrow().clone();
        let menu = self.kind.borrow().menu;
        let mut environment = if for_popup_window {
            context.environment().for_popup()
        } else {
            context.environment().clone()
        };
        // One deeper than the menu this is opened from.
        let level = untrack(|| context.environment().get::<MenuLevelKey>()) + 1;

        environment.set::<InMenuKey>(menu);

        if menu {
            environment.set::<MenuLevelKey>(level);
        }

        if for_popup_window && let Some(element) = self.element.get() {
            let before = untrack(|| context.environment().get::<OpenedFromKey>());

            environment.set::<OpenedFromKey>(Some(OpenedFrom::new(
                context.tree(),
                element,
                before,
                menu,
            )));
        }

        (environment, level)
    }

    /// Shows the content in the layer. Does nothing where there is none, as in a view that is not
    /// in a window.
    fn open(self: &Rc<Self>) {
        {
            let mut presence = self.presence.borrow_mut();

            if presence.open {
                return;
            }

            presence.open = true;
            presence.generation += 1;
        }

        *self.opened_at.borrow_mut() = self.where_it_opens();
        self.was_in_sight.set(false);

        if self.open_in_window_of_its_own() {
            return;
        }

        let context = self.context.borrow().clone();
        let options = self.options.borrow().clone();
        let kind = self.kind.borrow().clone();
        let content_fn = self.content.borrow().clone();

        let layer = untrack(|| {
            let environment = context.environment();
            let container = match options.boundary {
                FloatingBoundary::Container => environment.get::<ContainerLayerKey>(),
                _ => None,
            };

            container.or_else(|| environment.get::<FloatingLayerKey>())
        });
        let (Some(layer), Some(anchor)) = (layer, self.element.get()) else {
            self.presence.borrow_mut().open = false;

            return;
        };

        let before = layer.save_focus();
        let scope = Scope::new();
        let (environment, level) = self.prepare_popup_environment(false);
        let menu_level = kind.menu.then_some(level);
        let panel_context = context.with_environment(environment.clone());
        let (element, built) = scope.run(|| {
            untrack(|| {
                // The content is made, and mounted, in the environment of the view that opens it.
                let _environment = EnvironmentScope::enter(&environment);
                let built = content_fn(&environment);
                let element = built.lower(&panel_context);

                (element, built)
            })
        });

        let opened_at = self.opened_at();
        let token = layer.add(NewPanel {
            anchor: opened_at.as_ref().map_or(anchor, |at| at.on),
            placement: options.placement,
            dismiss: options.dismiss,
            dismissed: Some(self.closed_by_user()),
            interactive: !kind.look_only,
            element,
            scope,
            menu_level,
            opened_at,
            motion: self.resolve_motion(&environment),
            full_window: kind.full_window,
            starts_at_first: kind.starts_at_first(),
            before,
        });

        self.token.set(Some(token));
        *self.layer.borrow_mut() = Some(layer);
        *self.panel_content.borrow_mut() = Some((element, built));
    }

    /// The place in the view that the content is near, if it is not to be near all of it.
    fn where_it_opens(self: &Rc<Self>) -> Option<OpenedAt> {
        let kind = self.kind.borrow();
        let at = kind.at.as_ref().and_then(|at| at.borrow().clone());

        if at.is_some() || self.options.borrow().at.is_none() {
            return at;
        }

        let shared = Rc::downgrade(self);

        Some(OpenedAt::followed(
            self.element.get()?,
            Point::default(),
            Rc::new(move || shared.upgrade()?.place_in_the_options()),
        ))
    }

    /// Where the place in the view is that the options say the content is near. A tracked read.
    fn place_in_the_options(&self) -> Option<Rect> {
        let at = self.options.borrow().at.clone()?;
        let environment = self.context.borrow().environment().clone();

        Some(at.get(&environment))
    }

    /// Asks the host of popup windows to show the content, if there is one and the content is for
    /// the screen. Returns whether it was asked.
    fn open_in_window_of_its_own(self: &Rc<Self>) -> bool {
        let context = self.context.borrow().clone();
        let options = self.options.borrow().clone();
        let kind = self.kind.borrow().clone();

        if kind.full_window || options.boundary != FloatingBoundary::Screen {
            return false;
        }

        let Some(host) = untrack(|| context.environment().get::<PopupHostKey>()) else {
            return false;
        };
        let Some(anchor) = self.anchor_rect() else {
            return false;
        };
        let content = self.content.borrow().clone();
        let (environment, level) = self.prepare_popup_environment(true);
        let motion = self.resolve_motion(&environment);
        let exit = PopupExit::default();
        let its_exit = exit.clone();
        let layer = untrack(|| context.environment().get::<FloatingLayerKey>());
        let popup = host.open(PopupRequest {
            tooltip: kind.look_only,
            menu: kind.menu,
            level,
            placement: options.placement,
            anchor,
            // Made where the environment is the one the content is made in, as in the window.
            content: Rc::new(move |environment| {
                let _environment = EnvironmentScope::enter(environment);
                let content = content(environment);

                match &motion {
                    Some(motion) => View::new(MovingContent {
                        content,
                        motion: motion.clone(),
                        exit: its_exit.clone(),
                    }),
                    None => content,
                }
            }),
            environment,
            dismiss: options.dismiss,
            leaves_keys: kind.leaves_keys,
            starts_at_first: kind.starts_at_first(),
            exit,
            since: layer.map_or(0, |layer| layer.next()),
            on_close: self.closed_by_user(),
        });

        self.told.set(Some(anchor));
        *self.popup.borrow_mut() = Some((host, popup));

        true
    }

    /// Where in the view it was opened, if that is not near all of it. A copy, since the app can be asked for the place.
    fn opened_at(&self) -> Option<OpenedAt> {
        self.opened_at.borrow().clone()
    }

    /// Where the view the content is near is in the window, as it is drawn: or the place in it that the content is
    /// near instead, if that is not gone.
    fn anchor_rect(&self) -> Option<Rect> {
        let context = self.context.borrow();
        let tree = context.tree();

        if let Some(at) = self.opened_at() {
            let frame = tree.drawn_frame(at.on)?;

            return at.now(Point::new(frame.x, frame.y), tree.content_offset(at.on));
        }

        tree.drawn_frame(self.element.get()?)
    }

    /// Whether any of the view that the content is near can be seen, or the place at `anchor` that it is near instead.
    fn is_in_sight(&self, anchor: Option<Rect>) -> bool {
        let context = self.context.borrow();
        let tree = context.tree();

        match self.opened_at() {
            Some(at) if !at.of_the_view => anchor.is_some_and(|place| {
                let seen = tree.frame_in_sight(at.on);

                !seen.is_empty()
                    && place.x <= seen.max_x()
                    && place.max_x() >= seen.x
                    && place.y <= seen.max_y()
                    && place.max_y() >= seen.y
            }),
            _ => self
                .element
                .get()
                .is_some_and(|id| !tree.frame_in_sight(id).is_empty()),
        }
    }

    /// Closes the content, as the user does, once what it is for is scrolled out of sight or is gone. What was opened
    /// for something that cannot be seen, as a menu from the keyboard, stays until that was seen. A place in the view is
    /// gone when it has no `anchor`: the view says so, or the scroll view that it was in is not there any more.
    fn close_out_of_sight(self: &Rc<Self>, anchor: Option<Rect>) {
        if !self.options.borrow().dismiss.out_of_sight || !self.presence.borrow().open {
            return;
        }

        let gone = anchor.is_none() && self.opened_at().is_some_and(|at| !at.of_the_view);

        if !gone && self.is_in_sight(anchor) {
            self.was_in_sight.set(true);

            return;
        }

        if gone || self.was_in_sight.get() {
            // The frame that is being made shows it: it goes with the next one.
            let _defer = DeferEffects::new();

            (self.closed_by_user())();
        }
    }

    fn close(&self) {
        {
            let mut presence = self.presence.borrow_mut();

            if !std::mem::take(&mut presence.open) {
                return;
            }

            presence.generation += 1;
        }

        *self.panel_content.borrow_mut() = None;

        if let Some((host, popup)) = self.popup.borrow_mut().take() {
            host.close(popup);
            self.told.set(None);

            return;
        }

        let layer = self.layer.borrow_mut().take();

        if let (Some(layer), Some(token)) = (layer, self.token.take()) {
            layer.remove(token);
        }
    }

    /// The view that opens the content is unmounted: the content closes, and the binding, which
    /// would open it again, is set false if it still says it is open.
    fn end(&self) {
        let was_open = self.presence.borrow().open;

        self.close();

        if was_open {
            let is_presented = self.is_presented.get();

            untrack(|| {
                if is_presented.get() {
                    is_presented.set(false);
                }
            });
        }
    }

    /// What the layer calls when the user closes the content with a press outside or Escape. The
    /// content goes when the binding, set false here, is followed, after the event.
    fn closed_by_user(self: &Rc<Self>) -> Rc<dyn Fn()> {
        let shared = Rc::downgrade(self);
        let generation = self.presence.borrow().generation;

        Rc::new(move || {
            let Some(shared) = shared.upgrade() else {
                return;
            };

            {
                let mut presence = shared.presence.borrow_mut();

                if presence.generation != generation || !presence.wanted {
                    return;
                }

                presence.wanted = false;
                presence.dismissed = true;
            }

            shared.is_presented.get().set(false);
            shared.dismissals.set(shared.dismissals.peek() + 1);
        })
    }

    /// Tells the host of the popup, if there is one, that what it is near is somewhere else now.
    fn follow(&self, anchor: Rect) {
        if self.told.get() == Some(anchor) {
            return;
        }

        if let Some((host, popup)) = &*self.popup.borrow() {
            self.told.set(Some(anchor));
            host.move_to(*popup, anchor);
        }
    }

    /// Opens what was waiting for the view to be laid out.
    fn open_if_wanted(self: &Rc<Self>) {
        let wanted = {
            let presence = self.presence.borrow();

            presence.wanted && !presence.open
        };

        if wanted {
            self.open();
        }
    }
}

/// The view that the content is near, which it is drawn as.
struct FloatingAnchor {
    shared: Rc<Shared>,
}

impl FloatingAnchor {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for FloatingAnchor {
    fn name(&self) -> &'static str {
        "Floating"
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::content(layout, id).map_or(Size::default(), |content| {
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
        if let Some(content) = Self::content(layout, id) {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }

        self.shared.arranged.set(true);

        // Shown from the start: it has a place to be near now, and is opened once the layout is over.
        let waiting = {
            let presence = self.shared.presence.borrow();

            presence.wanted && !presence.open
        };

        if waiting {
            layout.request_sync(id);
        }
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        Self::content(layout, id)
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(content) = Self::content(layout, id) {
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
        Self::content(layout, id).is_some_and(|content| layout.hit_test(content, point, path))
    }
}

struct FloatingNode {
    anchor: View,
    content: FloatingContent,
    is_presented: Binding<bool>,
    options: FloatingOptions,
    kind: FloatingKind,
}

impl ViewNode for FloatingNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let shared = Shared::new(
            context,
            self.is_presented,
            self.content.clone(),
            self.options.clone(),
            self.kind.clone(),
        );
        let id = context.tree().insert(FloatingAnchor {
            shared: shared.clone(),
        });

        shared.element.set(Some(id));

        crate::view::update::watch_owned_children(context, id);

        let anchor = self.anchor.lower_owned(context);

        context.tree().attach(id, anchor);

        // Opened by a layout after the view has a place, from a point where the tree can change.
        let waiting = Rc::downgrade(&shared);

        context.tree().register_sync(
            id,
            Rc::new(move || {
                if let Some(shared) = waiting.upgrade() {
                    shared.open_if_wanted();
                }
            }),
        );

        shared.follow_binding(context, id);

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
            .and_then(|old| old.downcast_ref::<FloatingNode>())
        else {
            return false;
        };

        let Some(shared) = context
            .tree()
            .with_kind_mut(id, |element: &mut FloatingAnchor| element.shared.clone())
        else {
            return false;
        };

        // Changing presentation host mode while open requires a fresh mount.
        let is_open = shared.presence.borrow().open;
        if is_open
            && (self.options.boundary != old.options.boundary
                || self.options.at.is_some() != old.options.at.is_some()
                || self.kind.full_window != old.kind.full_window
                || self.kind.menu != old.kind.menu)
        {
            return false;
        }

        let reopen_changed = match (self.kind.reopen, old.kind.reopen) {
            (Some(a), Some(b)) => a != b,
            (None, None) => false,
            _ => true,
        };

        *shared.context.borrow_mut() = context.clone();
        *shared.content.borrow_mut() = self.content.clone();
        *shared.options.borrow_mut() = self.options.clone();
        *shared.kind.borrow_mut() = self.kind.clone();
        shared.is_presented.set(self.is_presented);

        if reopen_changed {
            shared
                .last_reopen
                .set(self.kind.reopen.map(|state| state.peek()));
        }

        let panel_content = shared.panel_content.borrow().clone();
        let layer = shared.layer.borrow().clone();

        if is_open
            && let Some((content_el, old_panel_view)) = panel_content
            && let (Some(layer), Some(token)) = (layer, shared.token.get())
        {
            let (panel_env, _) = shared.prepare_popup_environment(false);
            let panel_context = context.with_environment(panel_env.clone());
            let built = untrack(|| {
                let _env = EnvironmentScope::enter(&panel_env);

                (self.content)(&panel_env)
            });

            if let Some(next_el) = layer.update_panel(
                token,
                self.options.placement,
                self.options.dismiss,
                !self.kind.look_only,
                shared.resolve_motion(&panel_env),
                &old_panel_view,
                &built,
                content_el,
                &panel_context,
            ) {
                *shared.panel_content.borrow_mut() = Some((next_el, built));
            }
        }

        shared.swapped.set(shared.swapped.peek() + 1);

        crate::view::update::update_only_child(&self.anchor, &old.anchor, id, context)
    }
}

/// Makes the content of floating views from what is below the view.
pub(crate) fn floating_view(
    anchor: View,
    is_presented: Binding<bool>,
    content: FloatingContent,
    options: FloatingOptions,
    kind: FloatingKind,
) -> View {
    View::new(FloatingNode {
        anchor,
        content,
        is_presented,
        options,
        kind,
    })
}

/// Shows what `content` makes near the element `id`, which is laid out, while the binding says so and until the current
/// scope ends. The element has nothing else that is done for it after a frame is painted.
pub(crate) fn float_near(
    context: &LowerContext,
    id: ElementId,
    is_presented: Binding<bool>,
    content: FloatingContent,
    options: FloatingOptions,
    kind: FloatingKind,
) {
    let shared = Shared::new(context, is_presented, content, options, kind);

    shared.element.set(Some(id));
    shared.arranged.set(true);
    shared.follow_binding(context, id);
}

/// The modifier that shows `content` floating at a view.
pub(crate) fn floating(
    is_presented: Binding<bool>,
    content: FloatingContent,
    options: FloatingOptions,
    kind: FloatingKind,
) -> impl ModifierFn {
    move |anchor: View| floating_view(anchor, is_presented, content, options, kind)
}
