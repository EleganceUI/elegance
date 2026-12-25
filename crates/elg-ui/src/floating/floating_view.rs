//! A view that opens content near itself, in the layer of the window, while a binding says so.

use crate::controls::control::IntoBinding;
use crate::environment::{EnvironmentScope, EnvironmentValues};
use crate::floating::FloatingBoundary;
use crate::floating::floating_layer::{
    ContainerLayerKey, FloatingLayer, FloatingLayerKey, MenuLevelKey, NewPanel,
};
use crate::floating::opened_at::OpenedAt;
use crate::floating::opened_from::{OpenedFrom, OpenedFromKey};
use crate::floating::popup_host::{PopupHost, PopupHostKey, PopupRequest};
use crate::floating::{FloatingOptions, PopupMotion};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::tree::{ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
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
    /// Where in the view the content is near instead of all of it, as a menu opened at the pointer is. Read as the
    /// content opens.
    pub at: Option<Rc<RefCell<Option<OpenedAt>>>>,
    /// Bumped to reopen at a new `at` even while `is_presented` stays true across deferred effects.
    pub reopen: Option<State<u32>>,
    /// The motion that the style of the content has, for when the options give none.
    pub style_motion: Option<StyleMotion>,
    /// Renders full-window inside the window's floating layer (modal sheets and alerts), never in
    /// a separate OS popup window.
    pub full_window: bool,
}

/// What the style of a popup says of how it comes and goes, in the environment of its view.
pub(crate) type StyleMotion = fn(&EnvironmentValues) -> Option<PopupMotion>;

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

/// What the element and the effect of a floating view share.
struct Shared {
    presence: RefCell<Presence>,
    context: LowerContext,
    /// Makes the content, where the environment of the view is current.
    content: Rc<dyn Fn(&EnvironmentValues) -> View>,
    options: FloatingOptions,
    kind: FloatingKind,
    is_presented: Binding<bool>,
    /// Counts the closings by the user, so that the effect that follows the binding runs after one
    /// even if the binding ignored what was written to it.
    dismissals: State<i32>,
    element: Cell<Option<ElementId>>,
    /// Laid out once, which is when the view has a place to be near.
    arranged: Cell<bool>,
    token: Cell<Option<u64>>,
    layer: RefCell<Option<FloatingLayer>>,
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
        self.options
            .motion
            .clone()
            .or_else(|| {
                self.kind
                    .style_motion
                    .and_then(|style| untrack(|| style(environment)))
            })
            .filter(PopupMotion::animates)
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

        *self.opened_at.borrow_mut() = self.kind.at.as_ref().and_then(|at| at.borrow().clone());
        self.was_in_sight.set(false);

        if self.open_in_window_of_its_own() {
            return;
        }

        let layer = untrack(|| {
            let environment = self.context.environment();
            let container = match self.options.boundary {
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
        let mut environment = self.context.environment().clone();
        let menu_level = self.kind.menu.then(|| {
            // One deeper than the menu this is opened from.
            let level = untrack(|| environment.get::<MenuLevelKey>()) + 1;

            environment.set::<MenuLevelKey>(level);

            level
        });
        let context = self.context.with_environment(environment.clone());
        let element = scope.run(|| {
            untrack(|| {
                // The content is made, and mounted, in the environment of the view that opens it.
                let _environment = EnvironmentScope::enter(&environment);

                (self.content)(&environment).lower(&context)
            })
        });

        let opened_at = self.opened_at();
        let token = layer.add(NewPanel {
            anchor: opened_at.as_ref().map_or(anchor, |at| at.on),
            placement: self.options.placement,
            dismiss: self.options.dismiss,
            dismissed: Some(self.closed_by_user()),
            interactive: !self.kind.look_only,
            element,
            scope,
            menu_level,
            opened_at,
            motion: self.resolve_motion(&environment),
            full_window: self.kind.full_window,
            before,
        });

        self.token.set(Some(token));
        *self.layer.borrow_mut() = Some(layer);
    }

    /// Asks the host of popup windows to show the content, if there is one and the content is for
    /// the screen. Returns whether it was asked.
    fn open_in_window_of_its_own(self: &Rc<Self>) -> bool {
        if self.kind.full_window || self.options.boundary != FloatingBoundary::Screen {
            return false;
        }

        let Some(host) = untrack(|| self.context.environment().get::<PopupHostKey>()) else {
            return false;
        };
        let Some(anchor) = self.anchor_rect() else {
            return false;
        };
        let content = self.content.clone();
        let mut environment = self.context.environment().for_popup();

        // A menu knows how deep it is, from the menu it is opened from if there is one.
        let level = untrack(|| self.context.environment().get::<MenuLevelKey>()) + 1;

        if self.kind.menu {
            environment.set::<MenuLevelKey>(level);
        }

        if let Some(element) = self.element.get() {
            let before = untrack(|| self.context.environment().get::<OpenedFromKey>());

            environment.set::<OpenedFromKey>(Some(OpenedFrom::new(
                self.context.tree(),
                element,
                before,
                self.kind.menu,
            )));
        }

        let motion = self.resolve_motion(&environment);
        let layer = untrack(|| self.context.environment().get::<FloatingLayerKey>());
        let popup = host.open(PopupRequest {
            tooltip: self.kind.look_only,
            menu: self.kind.menu,
            level,
            placement: self.options.placement,
            anchor,
            // Made where the environment is the one the content is made in, as in the window.
            content: Rc::new(move |environment| {
                let _environment = EnvironmentScope::enter(environment);

                content(environment)
            }),
            environment,
            dismiss: self.options.dismiss,
            motion,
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
        let tree = self.context.tree();

        if let Some(at) = self.opened_at() {
            let frame = tree.drawn_frame(at.on)?;
            let place = at.now(Point::new(frame.x, frame.y), tree.content_offset(at.on))?;

            return Some(Rect::new(place.x, place.y, 0.0, 0.0));
        }

        tree.drawn_frame(self.element.get()?)
    }

    /// Whether any of the view that the content is near can be seen, or the place at `anchor` that it is near instead.
    fn is_in_sight(&self, anchor: Option<Rect>) -> bool {
        let tree = self.context.tree();

        match self.opened_at() {
            Some(at) if !at.of_the_view => anchor.is_some_and(|place| {
                let seen = tree.frame_in_sight(at.on);

                !seen.is_empty()
                    && (seen.x..=seen.max_x()).contains(&place.x)
                    && (seen.y..=seen.max_y()).contains(&place.y)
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
        if !self.options.dismiss.out_of_sight || !self.presence.borrow().open {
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
            untrack(|| {
                if self.is_presented.get() {
                    self.is_presented.set(false);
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

            shared.is_presented.set(false);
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

    fn grid_cell(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> crate::stacks::grid_view::GridCell {
        Self::content(layout, id).map_or_else(Default::default, |content| layout.grid_cell(content))
    }

    fn pane_size(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> Option<elg_reactive::Binding<Option<f32>>> {
        Self::content(layout, id).and_then(|content| layout.pane_size(content))
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| layout.layout_priority(content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| layout.z_index(content))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::content(layout, id).is_some_and(|content| layout.is_spacer(content))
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
    content: Rc<dyn Fn(&EnvironmentValues) -> View>,
    is_presented: Binding<bool>,
    options: FloatingOptions,
    kind: FloatingKind,
}

// TODO(update): update in place (`ViewNode::update`): update the anchor and the floating content, keeping it open where
// it is. Until then it is made again where its view changes.
impl ViewNode for FloatingNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let dismissals = State::new(0);
        let shared = Rc::new(Shared {
            presence: RefCell::default(),
            context: context.clone(),
            content: self.content.clone(),
            options: self.options.clone(),
            kind: self.kind.clone(),
            is_presented: self.is_presented,
            dismissals,
            element: Cell::new(None),
            arranged: Cell::new(false),
            token: Cell::new(None),
            layer: RefCell::new(None),
            popup: RefCell::new(None),
            told: Cell::new(None),
            opened_at: RefCell::new(None),
            was_in_sight: Cell::new(false),
            last_reopen: Cell::new(self.kind.reopen.map(|state| state.peek())),
        });
        let id = context.tree().insert(FloatingAnchor {
            shared: shared.clone(),
        });

        shared.element.set(Some(id));

        let anchor = self.anchor.lower(context);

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

        // A popup in a window of its own is told where it is to be near as it moves, once what is
        // drawn is known. That is also when it can have lost what it is for.
        let watching = Rc::downgrade(&shared);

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

        let following = shared.clone();
        let is_presented = self.is_presented;
        let reopen_state = self.kind.reopen;

        effect(move || {
            dismissals.get();

            let reopen = reopen_state.map(|state| state.get());
            let presented = is_presented.get();

            untrack(|| following.set_presented(presented, reopen));
        });

        // Ends with the scope above, before the elements go: what it shows goes first.
        on_scope_end(move || shared.end());

        id
    }
}

/// Makes the content of floating views from what is below the view.
pub(crate) fn floating_view(
    anchor: View,
    is_presented: Binding<bool>,
    content: Rc<dyn Fn(&EnvironmentValues) -> View>,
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

/// Content that floats near a view.
#[crate::dot_helpers]
pub trait FloatingExt: IntoView + Sized {
    /// Shows what `content` makes near this view, above the views of the window, while
    /// `is_presented` is true. A press outside it, or Escape, sets `is_presented` to false. The
    /// content is made each time it opens, where this view is.
    fn floating(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> View + 'static,
        options: FloatingOptions,
    ) -> View {
        floating_view(
            self.into_view(),
            is_presented.into_binding(),
            Rc::new(move |_| content()),
            options,
            FloatingKind::default(),
        )
    }

    /// The same, with the options that `options` sets on the defaults.
    fn floating_with(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> View + 'static,
        options: impl FnOnce(FloatingOptions) -> FloatingOptions,
    ) -> View {
        self.floating(is_presented, content, options(FloatingOptions::default()))
    }
}

impl<V: IntoView> FloatingExt for V {}
