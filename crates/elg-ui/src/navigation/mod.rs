//! The navigation stack: a root view and the pages that a path of routes says are pushed on it,
//! one of which shows at a time. The page below stays alive, with its state and scroll position,
//! until its route is taken off the path.

pub(crate) mod navigation_style;
pub(crate) mod split;

use crate::environment::prop::{IntoProp, Prop};
use crate::environment::{Environment, EnvironmentScope, EnvironmentValues};
use crate::events::event_element::handler_ref;
use crate::events::focus::FocusKey;
use crate::events::target::EventBinding;
use crate::events::{EventHandler, EventResult, FocusRole, KeyEvent, KeyKind, ScrollEvent};
use crate::ext::BasicView;
use crate::ext::EventExt;
use crate::graphics::paint::{DisplayList, append_faded, translate};
use crate::layout::Layout;
use crate::navigation::navigation_style::{
    AnyNavigationStackStyle, NavigationStackConfiguration, NavigationStackStyle,
    NavigationStackStyleKey,
};
use crate::styles::theme::ThemeColor;
use crate::tree::{Change, ElementId, ElementKind, TreeRef, WeakTreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::{Animated, Animation, current_animation};
use elg_core::throw_usage;
use elg_geometry::{CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{GesturePhase, Key};
use elg_reactive::{Binding, Scope, Signal, effect, on_scope_end, untrack};
use elg_render::display::{BoxShadowCommand, Clip, Command, RectCommand};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// How far the page below moves, as a share of the width, while another slides over it.
const UNDERNEATH_SHIFT: f32 = 0.3;
/// How far a swipe back must go, as a share of the width, to go back when it is let go.
const SWIPE_COMMIT: f32 = 0.35;
/// How fast a swipe back must be, in points a second, to go back whatever its distance.
const SWIPE_FLICK: f32 = 400.0;
/// How far back, in seconds, the speed of a swipe is taken from.
const SWIPE_VELOCITY_WINDOW: f64 = 0.1;

/// How a page comes in and goes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageTransition {
    /// A page slides in from the trailing edge over the one below, which moves a little.
    #[default]
    Slide,
    Fade,
    /// At once.
    None,
}

/// How the title of a page is made from its route.
pub type RouteTitle<Route> = Rc<dyn Fn(&Route) -> String>;

/// What makes the page of a route.
type RouteDestination<Route> = Rc<dyn Fn(&Route) -> View>;

/// How a navigation stack is made.
pub struct NavigationStackOptions<Route> {
    /// The title of the root.
    pub root_title: Prop<String>,
    /// The title of a page by its route; without it the titles of pages are empty.
    pub title: Option<RouteTitle<Route>>,
    pub transition: PageTransition,
    /// How pages come and go, unless the change is made inside `with_animation`; `None` for at
    /// once.
    pub animation: Option<Animation>,
    /// Alt+Left goes back, and so does a swipe of two fingers to the right on a touch pad.
    pub back_gestures: bool,
}

impl<Route> Default for NavigationStackOptions<Route> {
    fn default() -> Self {
        Self {
            root_title: String::new().into_prop(),
            title: None,
            transition: PageTransition::default(),
            animation: Some(Animation::smooth(0.35)),
            back_gestures: true,
        }
    }
}

/// A page that a route stands for: the route, how to tell it from another, and how to make the
/// view.
struct PageItem {
    value: Rc<dyn Any>,
    equals: fn(&dyn Any, &dyn Any) -> bool,
    view: Rc<dyn Fn() -> View>,
}

/// What the stack does besides showing pages.
#[derive(Clone)]
struct Behavior {
    transition: PageTransition,
    animation: Option<Animation>,
    back_gestures: bool,
}

/// A page that is alive: the route it was made for, the element that holds what it shows, and what
/// the view made, which ends before the element goes.
struct Page {
    value: Option<Rc<dyn Any>>,
    element: ElementId,
    /// The content element inside `element` (`PageElement`).
    content: ElementId,
    /// The view that made `content`.
    view: View,
    scope: Option<Scope>,
    covered: Rc<Cell<bool>>,
}

struct StackState {
    root: Page,
    pages: Vec<Page>,
    /// The page that was on top and is going away, while it slides or fades out.
    leaving: Option<Page>,
    /// The page that was on top when the last change began, while it moves out or the new top moves
    /// over it.
    from: Option<ElementId>,
    popping: bool,
    progress: Animated<f32>,
    initialized: bool,
    behavior: Behavior,
    background: Color,
    swipe: Animated<f32>,
    swipe_active: bool,
    swipe_declined: bool,
    swipe_start: f32,
    /// When the swipe was let go far enough to go back, so that one the app did not follow is not
    /// taken for the start of a later change.
    swipe_committed_at: f64,
    moves: Vec<(f64, f32)>,
}

impl StackState {
    fn top(&self) -> ElementId {
        self.pages
            .last()
            .map_or(self.root.element, |page| page.element)
    }

    /// The page that a swipe back shows.
    fn below(&self) -> ElementId {
        if self.pages.len() < 2 {
            self.root.element
        } else {
            self.pages[self.pages.len() - 2].element
        }
    }

    fn swiping(&self) -> bool {
        self.swipe_active || self.swipe.animating()
    }
}

type Shared = Rc<RefCell<StackState>>;

/// Whether the page for a route is the one that is alive for it.
fn same_route(old: &Option<Rc<dyn Any>>, item: &PageItem) -> bool {
    match old {
        Some(old) => {
            Rc::ptr_eq(old, &item.value) || (item.equals)(old.as_ref(), item.value.as_ref())
        }
        None => false,
    }
}

/// A page covered by another takes no focus, and the keys do not reach what is in it.
struct PageHandler {
    covered: Rc<Cell<bool>>,
}

impl EventHandler for PageHandler {
    fn focus_role(&self) -> FocusRole {
        if self.covered.get() {
            FocusRole::Blocks
        } else {
            FocusRole::Plain
        }
    }
}

/// What a page holds: layout and painting are those of its content.
struct PageElement {
    binding: EventBinding,
    covered: Rc<Cell<bool>>,
}

impl PageElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for PageElement {
    fn name(&self) -> &'static str {
        "Page"
    }

    /// A covered page is not there for a screen reader.
    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        info.hidden = self.covered.get();
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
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

/// Gives a swipe of two fingers back.
struct StackHandler {
    state: Shared,
    pop: Rc<RefCell<Rc<dyn Fn()>>>,
    tree: WeakTreeRef,
    id: Rc<Cell<Option<ElementId>>>,
}

impl StackHandler {
    fn changed(&self) {
        if let (Some(tree), Some(id)) = (self.tree.upgrade(), self.id.get()) {
            tree.invalidate_layout(id);
        }
    }
}

impl EventHandler for StackHandler {
    fn scroll(&mut self, event: &ScrollEvent, frame: Rect) -> EventResult {
        let consumed = |redraw| EventResult {
            consumed: true,
            redraw,
            cancellable: false,
        };
        let mut state = self.state.borrow_mut();

        if !state.behavior.back_gestures
            || event.phase == GesturePhase::None
            || state.pages.is_empty()
            || state.progress.animating()
        {
            return EventResult::NONE;
        }

        // The coasting after a swipe goes on only for one that is in use.
        if event.momentum {
            return if state.swipe_active {
                consumed(false)
            } else {
                EventResult::NONE
            };
        }

        let width = frame.width.max(1.0);
        let now = if event.time > 0.0 {
            event.time
        } else {
            elg_core::seconds_now()
        };

        if event.phase == GesturePhase::Began {
            state.swipe_declined = false;
            state.moves.clear();

            // A swipe whose end this never heard of is over.
            if state.swipe_active {
                state.swipe_active = false;
                state.swipe.set(0.0, None);
            }

            // Fingers down: scroll views under hear it too.
            if event.dx == 0.0 && event.dy == 0.0 {
                return EventResult::NONE;
            }
        }

        if state.swipe_declined {
            return EventResult::NONE;
        }

        if matches!(event.phase, GesturePhase::Ended | GesturePhase::Cancelled) {
            if !state.swipe_active {
                return EventResult::NONE;
            }

            state.swipe_active = false;

            // The speed toward going back.
            let mut velocity = 0.0_f32;

            if let [first, .., last] = state.moves.as_slice()
                && now - last.0 < 0.06
            {
                let distance: f32 = state.moves[1..].iter().map(|(_, delta)| *delta).sum();
                let span = last.0 - first.0;

                if span > 0.008 {
                    velocity = (-(f64::from(distance)) / span) as f32;
                }
            }

            let moved = *state.swipe.target();
            let commit = event.phase == GesturePhase::Ended
                && moved > 0.0
                && (moved > SWIPE_COMMIT || velocity > SWIPE_FLICK);

            if commit {
                state.swipe_start = moved;
                state.swipe_committed_at = elg_core::seconds_now();

                // If the path does not change, it snaps back; if it does, the change takes over.
                state.swipe.set(0.0, Some(&Animation::smooth(0.3)));

                drop(state);
                let pop = self.pop.borrow().clone();
                pop();
            } else {
                state.swipe.set(0.0, Some(&Animation::smooth(0.3)));

                drop(state);
            }

            self.changed();

            return consumed(true);
        }

        // A swipe back: sideways, with the fingers moving toward the start.
        if !state.swipe_active {
            if event.dx.abs() <= event.dy.abs() || event.dx >= 0.0 {
                state.swipe_declined = true;

                return EventResult::NONE;
            }

            state.swipe_active = true;
            state.swipe.set(0.0, None);
        }

        state
            .moves
            .retain(|(time, _)| *time >= now - SWIPE_VELOCITY_WINDOW);
        state.moves.push((now, event.dx));

        let target = (*state.swipe.target() - event.dx / width).clamp(0.0, 1.0);

        state.swipe.set(target, None);

        drop(state);
        self.changed();

        consumed(true)
    }
}

/// The stack of pages: it shows the top one, and moves between pages as a change of the path says.
struct StackElement {
    state: Shared,
    binding: Option<EventBinding>,
}

impl StackElement {
    /// A page that is put at the bounds of the stack.
    fn place_page(layout: &mut Layout<'_>, page: ElementId, bounds: Rect) {
        layout.place(
            page,
            Point::new(bounds.x, bounds.y),
            ProposedSize {
                width: Some(bounds.width),
                height: Some(bounds.height),
            },
        );
    }

    fn paint_page(layout: &mut Layout<'_>, page: ElementId, list: &DisplayList) -> DisplayList {
        let mut content = list.scratch();

        layout.paint(page, &mut content);
        content.draw_rings();

        content
    }

    /// `over` slides in over `under`, which moves a little, dimmed and with a shadow on it.
    #[allow(clippy::too_many_arguments)]
    fn paint_slide(
        layout: &mut Layout<'_>,
        bounds: Rect,
        background: Color,
        under: ElementId,
        over: ElementId,
        progress: f32,
        list: &mut DisplayList,
    ) {
        let mut children = Vec::new();
        let mut moved = Self::paint_page(layout, under, list);

        list.absorb(&moved);
        translate(
            &mut moved.commands,
            -bounds.width * UNDERNEATH_SHIFT * progress,
            0.0,
        );
        children.extend(moved.commands);

        // The page below dims.
        children.push(Command::Rect(RectCommand {
            rect: bounds,
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(Color::new(0.0, 0.0, 0.0, 0.08 * progress)),
            border: Color::CLEAR,
            border_width: 0.0,
        }));

        let over_rect = Rect::new(
            bounds.x + bounds.width * (1.0 - progress),
            bounds.y,
            bounds.width,
            bounds.height,
        );

        // A soft shadow on what is below, and the page itself is opaque while it moves.
        children.push(Command::BoxShadow(BoxShadowCommand {
            rect: over_rect,
            radii: CornerRadii::default(),
            color: Color::new(0.0, 0.0, 0.0, 0.18),
            radius: 12.0,
        }));
        children.push(Command::Rect(RectCommand {
            rect: over_rect,
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(background),
            border: Color::CLEAR,
            border_width: 0.0,
        }));

        let mut moved = Self::paint_page(layout, over, list);

        list.absorb(&moved);
        translate(&mut moved.commands, bounds.width * (1.0 - progress), 0.0);
        children.extend(moved.commands);

        list.commands.push(Command::Clip(Clip {
            rect: bounds,
            radii: CornerRadii::default(),
            children,
        }));
    }

    fn paint_fade(
        layout: &mut Layout<'_>,
        bounds: Rect,
        under: ElementId,
        over: ElementId,
        progress: f32,
        list: &mut DisplayList,
    ) {
        let mut inside = list.scratch();
        let below = Self::paint_page(layout, under, list);
        let above = Self::paint_page(layout, over, list);

        list.absorb(&below);
        list.absorb(&above);
        append_faded(&mut inside, below.commands, 1.0 - progress);
        append_faded(&mut inside, above.commands, progress);
        list.commands.push(Command::Clip(Clip {
            rect: bounds,
            radii: CornerRadii::default(),
            children: inside.commands,
        }));
    }
}

impl ElementKind for StackElement {
    fn name(&self) -> &'static str {
        "NavigationStack"
    }

    fn event_binding(&self) -> Option<EventBinding> {
        self.binding.clone()
    }

    /// It takes the space it is offered, so pages of different sizes do not resize it.
    fn measure(&mut self, layout: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        let top = self.state.borrow().top();
        let size = layout.size_that_fits(top, proposal);
        let take = |offered: Option<f32>, fallback: f32| match offered {
            Some(length) if length.is_finite() => length,
            _ => fallback,
        };

        Size::new(
            take(proposal.width, size.width),
            take(proposal.height, size.height),
        )
    }

    fn arrange(&mut self, layout: &mut Layout<'_>, id: ElementId, bounds: Rect, _: ProposedSize) {
        let (top, below, from, swiping, over) = {
            let state = self.state.borrow();

            (
                state.top(),
                state.below(),
                state.from,
                state.swiping(),
                // A transition that is over leaves what moved out to be let go.
                (state.leaving.is_some() || state.from.is_some()) && !state.progress.animating(),
            )
        };

        if swiping {
            Self::place_page(layout, below, bounds);
            Self::place_page(layout, top, bounds);

            return;
        }

        Self::place_page(layout, top, bounds);

        if let Some(from) = from {
            Self::place_page(layout, from, bounds);
        }

        // That is done outside the layout.
        if over {
            layout.request_sync(id);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let bounds = layout.frame_of(id);
        let state = self.state.borrow();

        if state.swiping() {
            list.animating |= state.swipe.animating();

            let background = state.background;
            let below = state.below();
            let top = state.top();
            let progress = 1.0 - state.swipe.current();

            drop(state);

            Self::paint_slide(layout, bounds, background, below, top, progress, list);

            return;
        }

        let moving = state.from.is_some() && state.progress.animating();

        if !moving {
            // The transition is over: what left is let go by the layout that follows.
            if state.leaving.is_some() || state.from.is_some() {
                layout.request_sync(id);
                list.animating = true;
            }

            let top = state.top();

            drop(state);
            layout.paint(top, list);

            return;
        }

        list.animating = true;

        let Some(from) = state.from else {
            return;
        };
        let (under, over) = if state.popping {
            (state.top(), from)
        } else {
            (from, state.top())
        };
        let progress = state.progress.current();
        let progress = if state.popping {
            1.0 - progress
        } else {
            progress
        };
        let (transition, background) = (state.behavior.transition, state.background);

        drop(state);

        match transition {
            PageTransition::Fade => Self::paint_fade(layout, bounds, under, over, progress, list),
            _ => Self::paint_slide(layout, bounds, background, under, over, progress, list),
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let (top, back_gestures, has_pages) = {
            let state = self.state.borrow();

            (
                state.top(),
                state.behavior.back_gestures,
                !state.pages.is_empty(),
            )
        };

        // With a page to go back to, the whole stack takes the swipes.
        layout.hit_test(top, point, path)
            || (back_gestures && has_pages && crate::events::contains(layout.frame_of(id), point))
    }
}

/// The place pages are made and ended in, and how the stack changes.
struct StackContext {
    tree: TreeRef,
    context: RefCell<LowerContext>,
    stack: ElementId,
    focus: RefCell<Option<crate::events::focus::FocusManager>>,
}

impl StackContext {
    /// Makes the page for a route.
    fn mount(&self, item: &PageItem) -> Page {
        let scope = Scope::new();
        let ctx = self.context.borrow().clone();
        let environment = ctx.environment().clone();
        let (view, content) = scope.run(|| {
            untrack(|| {
                let _environment = EnvironmentScope::enter(&environment);
                let view = (item.view)();
                let content = view.lower(&ctx);

                (view, content)
            })
        });
        let covered = Rc::new(Cell::new(false));
        let element = self.tree.insert(PageElement {
            covered: covered.clone(),
            binding: EventBinding {
                handler: handler_ref(PageHandler {
                    covered: covered.clone(),
                }),
                enabled: true,
                filtered: false,
                environment,
            },
        });

        self.tree.attach(element, content);
        self.tree.attach(self.stack, element);

        Page {
            value: Some(item.value.clone()),
            element,
            content,
            view,
            covered,
            scope: Some(scope),
        }
    }

    /// Updates `page`'s content inside its existing `PageElement` in place.
    fn update_page(&self, page: &mut Page, next_view: View) {
        use crate::view::update::UpdateOutcome;

        let ctx = self.context.borrow().clone();
        let environment = ctx.environment().clone();

        self.tree
            .with_kind_mut(page.element, |el: &mut PageElement| {
                el.binding.environment = environment.clone();
            });

        let Some(scope) = page.scope.take() else {
            return;
        };
        let outcome = scope.run(|| {
            untrack(|| {
                let _environment = EnvironmentScope::enter(&environment);

                next_view.update_outcome(&page.view, page.content, 0, &ctx)
            })
        });

        match outcome {
            UpdateOutcome::Updated => {
                page.scope = Some(scope);
                page.view = next_view;
            }
            UpdateOutcome::Replaced(made) => {
                self.tree.replace_child(page.element, page.content, made);
                page.scope = Some(scope);
                page.content = made;
                page.view = next_view;
            }
            UpdateOutcome::Failed => {
                drop(scope);
                self.tree.remove(page.content);

                let next_scope = Scope::new();
                let next_content = next_scope.run(|| {
                    untrack(|| {
                        let _environment = EnvironmentScope::enter(&environment);

                        next_view.lower(&ctx)
                    })
                });

                self.tree.attach(page.element, next_content);
                self.tree.invalidate_layout(page.element);

                page.scope = Some(next_scope);
                page.content = next_content;
                page.view = next_view;
            }
        }
    }

    /// Ends what the page made, and removes it.
    fn end(&self, mut page: Page) {
        // Effects end before the elements go.
        drop(page.scope.take());

        self.tree.remove(page.element);
    }

    /// The path changed: the pages that are in it stay, the ones that are not go, and the new
    /// ones are made. A page that was on top and is no longer may stay a while, to slide away.
    fn set_pages(&self, state: &Shared, items: &[PageItem], force_update: bool) {
        // Restoring a path when the stack first mounts does not animate.
        let animation = {
            let state = state.borrow();

            if state.initialized && state.behavior.transition != PageTransition::None {
                current_animation()
                    .map(|animation| (*animation).clone())
                    .or_else(|| state.behavior.animation.clone())
            } else {
                None
            }
        };

        state.borrow_mut().initialized = true;
        self.tree.invalidate_paint(self.stack);

        let kept = {
            let state = state.borrow();
            let mut kept = 0;

            while kept < state.pages.len()
                && kept < items.len()
                && same_route(&state.pages[kept].value, &items[kept])
            {
                kept += 1;
            }

            if !force_update && kept == state.pages.len() && kept == items.len() {
                return;
            }

            kept
        };

        if force_update && kept > 0 {
            let env = self.context.borrow().environment().clone();
            let mut kept_pages: Vec<Page> = state.borrow_mut().pages.drain(..kept).collect();

            for (page, item) in kept_pages.iter_mut().zip(&items[..kept]) {
                let next_view = untrack(|| {
                    let _env = EnvironmentScope::enter(&env);

                    (item.view)()
                });

                self.update_page(page, next_view);
                page.value = Some(item.value.clone());
            }

            let mut s = state.borrow_mut();
            let rest = std::mem::take(&mut s.pages);

            kept_pages.extend(rest);
            s.pages = kept_pages;

            if s.pages.len() == items.len() && kept == items.len() {
                return;
            }
        }

        let old_top = state.borrow().top();
        let removed: Vec<Page> = state.borrow_mut().pages.drain(kept..).collect();
        let count = removed.len();
        let mut removed_top = None;

        // The top of what went may stay a little longer, to slide away; the others go now.
        for (index, page) in removed.into_iter().enumerate() {
            if index + 1 == count {
                removed_top = Some(page);
            } else {
                self.end(page);
            }
        }

        let mounted: Vec<Page> = items[kept..].iter().map(|item| self.mount(item)).collect();

        state.borrow_mut().pages.extend(mounted);

        let new_top = {
            let state = state.borrow();
            let new_top = state.top();

            state.root.covered.set(state.root.element != new_top);

            for page in &state.pages {
                page.covered.set(page.element != new_top);
            }

            new_top
        };

        if let Some(page) = &removed_top {
            page.covered.set(true);
        }

        // Focus does not stay on a page that is out of sight: the window has none.
        let focus = self.focus.borrow().clone();

        if let Some(focus) = &focus
            && old_top != new_top
            && focus.contains_focus(old_top)
        {
            focus.focus(None, false, false);
        }

        // A pop reveals a page that was there; anything else slides a page in.
        let popping = removed_top.is_some() && kept == items.len();
        let (unfinished, start) = {
            let mut state = state.borrow_mut();

            state.popping = popping;

            // An unfinished transition ends here, and so does a swipe: one that was let go far
            // enough carries on from where the fingers left the page, when a popping transition runs.
            let start = std::mem::take(&mut state.swipe_start);
            let start = if popping
                && state.behavior.transition != PageTransition::None
                && elg_core::seconds_now() - state.swipe_committed_at < 1.0
            {
                start
            } else {
                0.0
            };

            state.swipe_active = false;
            state.swipe.set(0.0, None);

            (state.leaving.take(), start)
        };

        if let Some(page) = unfinished {
            self.end(page);
        }

        let run = if start > 0.0 && animation.is_some() {
            Some(Animation::smooth(0.3))
        } else {
            animation
        };

        match run {
            Some(animation) => {
                let mut state = state.borrow_mut();

                state.from = Some(old_top);
                state.leaving = removed_top;
                state.progress.set(if popping { start } else { 0.0 }, None);
                state.progress.set(1.0, Some(&animation));
            }
            None => {
                {
                    let mut state = state.borrow_mut();

                    state.from = None;
                    state.progress.set(1.0, None);
                }

                if let Some(page) = removed_top {
                    self.end(page);
                }
            }
        }

        self.tree.invalidate_layout(self.stack);
    }

    /// A transition is over: what moved out is let go.
    fn finish(&self, state: &Shared) {
        let leaving = {
            let mut state = state.borrow_mut();

            if state.progress.animating() || state.swiping() {
                return;
            }

            state.from = None;

            state.leaving.take()
        };

        if let Some(page) = leaving {
            self.end(page);
        }

        self.tree.invalidate_layout(self.stack);
    }
}

struct StackShared {
    pages_ctx: Rc<StackContext>,
    pages_fn: RefCell<Rc<dyn Fn() -> Vec<PageItem>>>,
    pop: Rc<RefCell<Rc<dyn Fn()>>>,
    force_update: Cell<bool>,
    swapped: elg_reactive::State<u64>,
}

struct StackNode {
    root: View,
    pages: Rc<dyn Fn() -> Vec<PageItem>>,
    pop: Rc<dyn Fn()>,
    behavior: Behavior,
}

impl ViewNode for StackNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let tree = context.tree().clone();
        let environment = context.environment().clone();
        let id_slot: Rc<Cell<Option<ElementId>>> = Rc::default();

        // The root is a page that is always there.
        let root_scope = Scope::new();
        let root_content = root_scope.run(|| self.root.lower(context));
        let root_covered = Rc::new(Cell::new(false));
        let root_element = tree.insert(PageElement {
            covered: root_covered.clone(),
            binding: EventBinding {
                handler: handler_ref(PageHandler {
                    covered: root_covered.clone(),
                }),
                enabled: true,
                filtered: false,
                environment: environment.clone(),
            },
        });

        tree.attach(root_element, root_content);

        let state: Shared = Rc::new(RefCell::new(StackState {
            root: Page {
                value: None,
                element: root_element,
                content: root_content,
                view: self.root.clone(),
                covered: root_covered,
                scope: Some(root_scope),
            },
            pages: Vec::new(),
            leaving: None,
            from: None,
            popping: false,
            progress: Animated::new(1.0),
            initialized: false,
            behavior: self.behavior.clone(),
            background: Color::CLEAR,
            swipe: Animated::new(0.0),
            swipe_active: false,
            swipe_declined: false,
            swipe_start: 0.0,
            swipe_committed_at: 0.0,
            moves: Vec::new(),
        }));
        let pop = Rc::new(RefCell::new(self.pop.clone()));
        let enabled = !untrack(|| environment.get::<crate::DisabledKey>());
        let binding = self.behavior.back_gestures.then(|| EventBinding {
            handler: handler_ref(StackHandler {
                state: state.clone(),
                pop: pop.clone(),
                tree: tree.downgrade(),
                id: id_slot.clone(),
            }),
            enabled,
            filtered: false,
            environment,
        });
        let id = tree.insert(StackElement {
            state: state.clone(),
            binding,
        });

        if self.behavior.back_gestures {
            context.bind_as(
                id,
                "enabled",
                Prop::from_environment(|environment: &EnvironmentValues| {
                    !environment.get::<crate::DisabledKey>()
                }),
                |element: &mut StackElement, enabled| {
                    if let Some(binding) = &mut element.binding {
                        binding.enabled = enabled;
                    }

                    Change::None
                },
            );
        }

        id_slot.set(Some(id));
        tree.attach(id, root_element);

        context.bind_as(
            id,
            "background",
            Prop::from_environment(|environment| environment.color(ThemeColor::Background)),
            |element: &mut StackElement, color| {
                element.state.borrow_mut().background = color;

                Change::None
            },
        );

        let pages = Rc::new(StackContext {
            tree: tree.clone(),
            context: RefCell::new(context.clone()),
            stack: id,
            focus: RefCell::new(untrack(|| context.environment().get::<FocusKey>())),
        });

        let shared = Rc::new(StackShared {
            pages_ctx: pages.clone(),
            pages_fn: RefCell::new(self.pages.clone()),
            pop,
            force_update: Cell::new(false),
            swapped: elg_reactive::State::new(0),
        });

        tree.keep_binding(id, "nav_stack", shared.clone());

        // What goes when a transition is over goes after a layout, outside it.
        let (finishing, finished_state) = (Rc::downgrade(&pages), state.clone());

        tree.register_sync(
            id,
            Rc::new(move || {
                if let Some(pages) = finishing.upgrade() {
                    pages.finish(&finished_state);
                }
            }),
        );

        // The path is read here, so the stack follows it; mounting the pages is not.
        let following = state.clone();

        effect(move || {
            shared.swapped.get();

            let items = (shared.pages_fn.borrow())();
            let force = shared.force_update.replace(false);

            untrack(|| shared.pages_ctx.set_pages(&following, &items, force));
        });

        // Ends with the scope above: the pages first, then the elements.
        on_scope_end(move || {
            let pages_to_end: Vec<Page> = {
                let mut state = state.borrow_mut();
                let mut all: Vec<Page> = state.pages.drain(..).collect();

                all.extend(state.leaving.take());

                all
            };

            for page in pages_to_end {
                drop(page.scope);
            }

            let root_scope = state.borrow_mut().root.scope.take();

            drop(root_scope);
            drop(pages);
        });

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<StackNode>()) else {
            return false;
        };

        if self.behavior.back_gestures != old.behavior.back_gestures {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "nav_stack")
            .and_then(|shared| shared.downcast::<StackShared>().ok())
        else {
            return false;
        };

        let Some(state) = context
            .tree()
            .with_kind_mut(id, |element: &mut StackElement| {
                if let Some(binding) = &mut element.binding {
                    binding.environment = context.environment().clone();
                }

                element.state.clone()
            })
        else {
            return false;
        };

        state.borrow_mut().behavior = self.behavior.clone();
        *shared.pop.borrow_mut() = self.pop.clone();
        *shared.pages_ctx.context.borrow_mut() = context.clone();
        *shared.pages_ctx.focus.borrow_mut() = untrack(|| context.environment().get::<FocusKey>());

        let mut ok = context.rebind::<StackElement, Color>(
            id,
            "background",
            Prop::from_environment(|environment| environment.color(ThemeColor::Background)),
        );

        if self.behavior.back_gestures {
            ok &= context.rebind::<StackElement, bool>(
                id,
                "enabled",
                Prop::from_environment(|environment: &EnvironmentValues| {
                    !environment.get::<crate::DisabledKey>()
                }),
            );
        }

        if !ok {
            return false;
        }

        // Update the root page in place without holding `state` borrowed across user views.
        let mut root_page = {
            let mut s = state.borrow_mut();
            let placeholder = Page {
                value: None,
                element: s.root.element,
                content: s.root.content,
                view: View::empty(),
                scope: None,
                covered: s.root.covered.clone(),
            };

            std::mem::replace(&mut s.root, placeholder)
        };

        shared
            .pages_ctx
            .update_page(&mut root_page, self.root.clone());
        state.borrow_mut().root = root_page;

        *shared.pages_fn.borrow_mut() = self.pages.clone();
        shared.force_update.set(true);
        shared.swapped.set(shared.swapped.peek() + 1);

        true
    }
}

type TitlesBuilder = Rc<dyn Fn(&EnvironmentValues) -> Vec<String>>;

struct StyledStackShared {
    make_titles: RefCell<TitlesBuilder>,
    environment: RefCell<EnvironmentValues>,
    pop: RefCell<Rc<dyn Fn()>>,
    pages: crate::view::update::ViewSlot,
    swapped: elg_reactive::State<u64>,
}

/// A navigation stack as the environment's style puts it.
struct StyledStack {
    pages: View,
    make_titles: TitlesBuilder,
    pop: Rc<dyn Fn()>,
    style: Option<AnyNavigationStackStyle>,
}

impl ViewNode for StyledStack {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| Environment::<NavigationStackStyleKey>::new().get()));
        let pages_slot = crate::view::update::ViewSlot::new(self.pages.clone());
        let shared = Rc::new(StyledStackShared {
            make_titles: RefCell::new(self.make_titles.clone()),
            environment: RefCell::new(context.environment().clone()),
            pop: RefCell::new(self.pop.clone()),
            pages: pages_slot.clone(),
            swapped: elg_reactive::State::new(0),
        });
        let titles = {
            let shared = shared.clone();

            Signal::new(move || {
                shared.swapped.get();

                let env = shared.environment.borrow().clone();
                let make = shared.make_titles.borrow().clone();

                make(&env)
            })
        };
        let back: Rc<dyn Fn()> = {
            let shared = shared.clone();

            Rc::new(move || {
                let pop = shared.pop.borrow().clone();

                pop();
            })
        };
        let count = titles;
        let body = style.0.make_body(NavigationStackConfiguration {
            pages: pages_slot.view(),
            titles,
            can_go_back: Signal::new(move || count.get().len() > 1),
            back,
        });
        let id = body.lower(context);

        context.tree().add_component(id, shared);

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> crate::view::update::UpdateOutcome {
        use crate::view::update::UpdateOutcome;

        if old
            .as_any()
            .and_then(|old| old.downcast_ref::<StyledStack>())
            .is_none()
        {
            return UpdateOutcome::Failed;
        }

        let Some(shared) = context
            .tree()
            .component(id, depth)
            .and_then(|entry| entry.downcast::<StyledStackShared>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        *shared.make_titles.borrow_mut() = self.make_titles.clone();
        *shared.environment.borrow_mut() = context.environment().clone();
        *shared.pop.borrow_mut() = self.pop.clone();
        shared.swapped.set(shared.swapped.peek() + 1);
        shared.pages.update(&self.pages);

        UpdateOutcome::Updated
    }
}

/// A root view and the pages that a path of routes puts on it. The path is a binding: pushing a
/// route onto it shows its page, taking one off goes back. A page is made from its route, and
/// stays alive, with its state, while its route is in the path.
pub struct NavigationStack<Route: 'static> {
    path: Binding<Vec<Route>>,
    root: View,
    destination: Option<RouteDestination<Route>>,
    options: NavigationStackOptions<Route>,
    style: Option<AnyNavigationStackStyle>,
}

#[crate::dot_helpers]
impl<Route: Clone + PartialEq + 'static> NavigationStack<Route> {
    pub fn new<V: IntoView>(
        path: impl crate::controls::control::IntoBinding<Vec<Route>>,
        root: impl IntoView,
        destination: impl Fn(&Route) -> V + 'static,
    ) -> Self {
        Self::with_path(path).root(root).destination(destination)
    }

    /// A stack with an empty root and no pages yet: `root` and `destination` give them, and showing
    /// it without a destination is a usage error.
    pub fn with_path(path: impl crate::controls::control::IntoBinding<Vec<Route>>) -> Self {
        Self {
            path: path.into_binding(),
            root: View::empty(),
            destination: None,
            options: NavigationStackOptions::default(),
            style: None,
        }
    }

    pub fn root(mut self, root: impl IntoView) -> Self {
        self.root = root.into_view();

        self
    }

    /// The page for a route.
    pub fn destination<V: IntoView>(mut self, destination: impl Fn(&Route) -> V + 'static) -> Self {
        self.destination = Some(Rc::new(move |route| destination(route).into_view()));

        self
    }

    /// The title of the root, for the style: a bar shows it, and on the back button once a page is
    /// pushed. Static or reactive.
    pub fn root_title(mut self, title: impl IntoProp<String>) -> Self {
        self.options.root_title = title.into_prop();

        self
    }

    /// The title of a pushed page, by its route.
    pub fn title(mut self, title: impl Fn(&Route) -> String + 'static) -> Self {
        self.options.title = Some(Rc::new(title));

        self
    }

    pub fn transition(mut self, transition: impl Into<PageTransition>) -> Self {
        self.options.transition = transition.into();

        self
    }

    /// For pushes and pops that are not made inside `with_animation`; `None` for at once.
    pub fn animation(mut self, animation: Option<Animation>) -> Self {
        self.options.animation = animation;

        self
    }

    /// Whether Alt+Left, and a swipe of two fingers to the right on a touch pad, go back.
    pub fn back_gestures(mut self, enabled: bool) -> Self {
        self.options.back_gestures = enabled;

        self
    }

    pub fn options(mut self, options: NavigationStackOptions<Route>) -> Self {
        self.options = options;

        self
    }

    /// Overrides the style of this navigation stack.
    pub fn style(mut self, style: impl NavigationStackStyle) -> Self {
        self.style = Some(AnyNavigationStackStyle::new(style));

        self
    }
}

impl<Route: Clone + PartialEq + 'static> IntoView for NavigationStack<Route> {
    fn into_view(self) -> View {
        fn equal<Route: PartialEq + 'static>(a: &dyn Any, b: &dyn Any) -> bool {
            matches!((a.downcast_ref::<Route>(), b.downcast_ref::<Route>()), (Some(a), Some(b)) if a == b)
        }

        let path = self.path;
        let Some(destination) = self.destination else {
            throw_usage("NavigationStack needs a destination for its routes");
        };
        let pages = {
            // Reading the path is what the stack follows.
            Rc::new(move || {
                path.get()
                    .into_iter()
                    .map(|route| {
                        let route = Rc::new(route);
                        let (shown, destination) = (route.clone(), destination.clone());

                        PageItem {
                            value: route,
                            equals: equal::<Route>,
                            view: Rc::new(move || destination(&shown)),
                        }
                    })
                    .collect::<Vec<PageItem>>()
            })
        };
        let make_titles: TitlesBuilder = {
            let (path, root_title, title) = (
                path,
                self.options.root_title.clone(),
                self.options.title.clone(),
            );

            Rc::new(move |environment| {
                let mut titles = vec![root_title.get(environment)];

                titles.extend(path.get().iter().map(|route| match &title {
                    Some(title) => title(route),
                    None => String::new(),
                }));

                titles
            })
        };
        let pop: Rc<dyn Fn()> = {
            Rc::new(move || {
                let mut routes = untrack(|| path.get());

                if routes.pop().is_some() {
                    path.set(routes);
                }
            })
        };
        let behavior = Behavior {
            transition: self.options.transition,
            animation: self.options.animation.clone(),
            back_gestures: self.options.back_gestures,
        };
        let back_gestures = behavior.back_gestures;
        let pages_view = View::new(StackNode {
            root: self.root,
            pages,
            pop: pop.clone(),
            behavior,
        });
        let stack = View::new(StyledStack {
            pages: pages_view,
            make_titles,
            pop: pop.clone(),
            style: self.style,
        });

        if !back_gestures {
            return stack;
        }

        // Alt+Left, as in browsers and file managers.
        stack.on_key(move |event: &KeyEvent| {
            if event.kind != KeyKind::Down
                || event.repeat
                || event.key != Key::Left
                || !event.modifiers.alt
                || event.modifiers.control
                || event.modifiers.shift
                || event.modifiers.super_key
                || untrack(|| path.get().is_empty())
            {
                return false;
            }

            pop();

            true
        })
    }
}

impl<Route: Clone + PartialEq + 'static> BasicView for NavigationStack<Route> {}
