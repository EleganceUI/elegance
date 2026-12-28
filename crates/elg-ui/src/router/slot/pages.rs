//! The pages of a slot: the one that is shown, and those before it in the history that are kept for Back.

use super::room::Surroundings;
use super::stage::{Leaving, SharedStage, Slide};
use super::swipe::{LetGo, settling};
use super::{
    PageBehavior, ResolvedRoute, ResolvedSnapshot, RouterDepthKey, RouterOutlet, RouterOutletKey,
    Slot, SlotTransition,
};
use crate::events::focus::{FocusKey, FocusManager, can_have_focus};
use crate::layout::matched_geometry::{matches_leave, matches_return};
use crate::router::navigator::{NavigationDirection, RouterKey};
use crate::router::url_path::UrlPath;
use crate::tree::{ElementId, TreeRef};
use crate::view::update::UpdateOutcome;
use crate::view::{LowerContext, View};
use elg_animation::{Animation, Transition, current_animation};
use elg_reactive::{Scope, State, is_tracking, untrack, without_scope};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Whether a page is the one that is shown, and what the router was at when it was. What is in a covered page reads
/// that, and not where the router is now, which is another page's.
pub(crate) struct Presence {
    /// That of the page around this one.
    around: Option<Rc<Presence>>,
    /// Whether the page is for one path, and not a layout around others.
    is_leaf: bool,
    covered: State<bool>,
    ended: Cell<bool>,
    seen: State<Seen>,
}

#[derive(Clone, PartialEq)]
struct Seen {
    url: UrlPath,
    title: Option<String>,
}

impl Seen {
    fn at(resolved: &ResolvedRoute) -> Self {
        Self {
            url: resolved.url.clone(),
            title: resolved.title.clone(),
        }
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.covered.dispose();
        self.seen.dispose();
    }
}

impl Presence {
    fn new(around: Option<Rc<Self>>, is_leaf: bool, resolved: &ResolvedRoute) -> Rc<Self> {
        Rc::new(Self {
            around,
            is_leaf,
            covered: without_scope(|| State::new(false)),
            ended: Cell::new(false),
            seen: without_scope(|| State::new(Seen::at(resolved))),
        })
    }

    /// The page shows `resolved`: a covered one is in sight again.
    fn show(&self, resolved: &ResolvedRoute) {
        self.seen.set(Seen::at(resolved));
        self.covered.set(false);
    }

    /// Whether neither the page nor one around it is covered. A tracked read. A page that is gone is not covered.
    pub(crate) fn is_shown(&self) -> bool {
        self.ended.get()
            || (!self.covered.get() && self.around.as_ref().is_none_or(|around| around.is_shown()))
    }

    /// Whether the router has gone from the page to `current` and the slot has not followed it yet: a value that is
    /// computed until then is for the page as it is. A tracked read.
    pub(crate) fn is_behind(&self, current: &UrlPath) -> bool {
        self.is_leaf
            && !self.ended.get()
            && is_tracking()
            && !self.seen.with(|seen| seen.url.same_path(current))
    }

    /// What the router was at when the page was shown last. A tracked read.
    pub(crate) fn url(&self) -> UrlPath {
        self.seen.with(|seen| seen.url.clone())
    }

    /// The title of the route then. A tracked read.
    pub(crate) fn title(&self) -> Option<String> {
        self.seen.with(|seen| seen.title.clone())
    }
}

/// What a slot made for a layout or the view of a route.
struct Page {
    key: String,
    /// The first and the last entry of the history that it is for, up to where the router is.
    first: usize,
    last: usize,
    scope: Option<Scope>,
    /// The child of the slot: what `view` made, or a transition around it.
    element: ElementId,
    lowered: ElementId,
    /// Whether the view has a transition of its own, which goes before that of the slot.
    own_transition: bool,
    view: View,
    presence: Rc<Presence>,
    /// What the slot inside it shows.
    outlet: RouterOutlet,
    /// What had focus in it as it was covered.
    focused: Option<ElementId>,
}

#[derive(Default)]
struct Shown {
    generation: u64,
    page: Option<Page>,
    /// The covered pages, the one that was shown last at the end.
    kept: Vec<Page>,
}

pub(super) struct SlotShared {
    depth: usize,
    transition: RefCell<SlotTransition>,
    animation: RefCell<Option<Animation>>,
    context: RefCell<LowerContext>,
    shown: RefCell<Shown>,
    stage: SharedStage,
    pub(super) outlet: Option<RouterOutlet>,
}

impl SlotShared {
    pub(super) fn new(
        slot: &Slot,
        context: &LowerContext,
        depth: usize,
        stage: SharedStage,
        outlet: Option<RouterOutlet>,
    ) -> Self {
        Self {
            depth,
            transition: RefCell::new(slot.transition.clone()),
            animation: RefCell::new(slot.animation.clone()),
            context: RefCell::new(context.clone()),
            shown: RefCell::default(),
            stage,
            outlet,
        }
    }

    pub(super) fn update(&self, slot: &Slot, context: &LowerContext) {
        *self.transition.borrow_mut() = slot.transition.clone();
        *self.animation.borrow_mut() = slot.animation.clone();
        *self.context.borrow_mut() = context.clone();
    }

    fn behavior(&self) -> PageBehavior {
        self.outlet.as_ref().map_or(
            PageBehavior {
                keep: 0,
                swipe_back: false,
            },
            |outlet| outlet.behavior,
        )
    }

    fn focus(&self) -> Option<FocusManager> {
        let context = self.context.borrow();

        untrack(|| context.environment().get::<FocusKey>())
    }

    /// What a page is lowered into: the environment of the slot, and in it what the page is to what is inside.
    fn context_of(&self, presence: &Rc<Presence>, outlet: &RouterOutlet) -> LowerContext {
        let around = self.context.borrow();
        let mut environment = around.environment().clone();
        let navigator = untrack(|| environment.get::<RouterKey>());

        environment.set::<RouterDepthKey>(self.depth + 1);
        environment.set::<RouterOutletKey>(Some(outlet.clone()));
        environment.set::<RouterKey>(navigator.in_page(presence.clone()));

        around.with_environment(environment)
    }

    fn mount(&self, tree: &TreeRef, target: Target, resolved: &Rc<ResolvedRoute>) -> Page {
        let around = {
            let context = self.context.borrow();

            untrack(|| context.environment().get::<RouterKey>()).page()
        };
        let presence = Presence::new(around, target.is_leaf, resolved);
        let scope = Scope::new();
        let outlet = scope.run(|| RouterOutlet {
            resolved: State::new(ResolvedSnapshot(resolved.clone())),
            behavior: self.behavior(),
        });
        let context = self.context_of(&presence, &outlet);
        let lowered = scope.run(|| target.view.lower(&context));
        let (element, own_transition) = with_page_transition(tree, lowered);

        Page {
            key: target.key,
            first: resolved.position,
            last: resolved.position,
            scope: Some(scope),
            element,
            lowered,
            own_transition,
            view: target.view,
            presence,
            outlet,
            focused: None,
        }
    }

    /// Has `page` show `view` for the route, in place where the view can be updated. What the view makes and does as it
    /// is updated is in a page that is shown.
    fn update_page(
        &self,
        tree: &TreeRef,
        slot: ElementId,
        page: &mut Page,
        view: View,
        resolved: &Rc<ResolvedRoute>,
    ) {
        page.presence.show(resolved);
        // The slot inside reads it as the view is updated.
        page.outlet.resolved.set(ResolvedSnapshot(resolved.clone()));

        let Some(scope) = page.scope.take() else {
            return;
        };
        let context = self.context_of(&page.presence, &page.outlet);
        let outcome =
            scope.run(|| untrack(|| view.update_outcome(&page.view, page.lowered, 0, &context)));

        match outcome {
            UpdateOutcome::Updated => {}
            UpdateOutcome::Replaced(made) => page.take_element(tree, slot, made),
            UpdateOutcome::Failed => {
                // What the page made ends, and it is made again where it was, with no transition.
                drop(scope);
                tree.remove(page.element);

                let scope = Scope::new();

                page.outlet.resolved = scope.run(|| State::new(ResolvedSnapshot(resolved.clone())));

                let context = self.context_of(&page.presence, &page.outlet);

                page.lowered = scope.run(|| view.lower(&context));
                (page.element, page.own_transition) = with_page_transition(tree, page.lowered);
                page.scope = Some(scope);
                page.view = view;

                tree.attach(slot, page.element);
                tree.invalidate_layout(slot);

                return;
            }
        }

        page.scope = Some(scope);
        page.view = view;
    }

    /// Takes `page` out of sight and keeps it.
    fn cover(&self, tree: &TreeRef, page: &mut Page) {
        page.presence.covered.set(true);
        matches_leave(tree, page.element);

        // Focus does not stay on what is out of sight.
        if let Some(focus) = self.focus()
            && focus.contains_focus(page.element)
        {
            page.focused = focus.focused();
            focus.focus(None, false, false);
        }
    }

    /// Ends a page that is covered.
    fn discard(&self, tree: &TreeRef, mut page: Page) {
        page.end();

        // One that is on its way out goes when it is out of sight.
        let is_leaving = self
            .stage
            .borrow_mut()
            .leaving_mut(page.element)
            .map(|leaving| leaving.kept = false)
            .is_some();

        if !is_leaving {
            tree.remove(page.element);
        }
    }
}

impl Page {
    /// Whether the page is for the entry at `position` with `key`.
    fn is_for(&self, key: &str, position: usize) -> bool {
        self.key == key && (self.first..=self.last).contains(&position)
    }

    /// Puts `made` in the place of what the view made before. It may have a transition of its own now, or no longer.
    fn take_element(&mut self, tree: &TreeRef, slot: ElementId, made: ElementId) {
        let is_wrapped = self.element != self.lowered;

        if is_wrapped && !tree.is_transition(made) {
            tree.replace_child(self.element, self.lowered, made);
        } else {
            let (element, own_transition) = with_page_transition(tree, made);

            tree.replace_child(slot, self.element, element);
            self.element = element;
            self.own_transition = own_transition;
        }

        self.lowered = made;
    }

    /// Ends what the page made. Its element is left to be removed.
    fn end(&mut self) {
        self.presence.ended.set(true);

        drop(self.scope.take());
    }
}

/// The element of a page: `lowered` with a transition around it, unless it has one. Whether it has is told too.
fn with_page_transition(tree: &TreeRef, lowered: ElementId) -> (ElementId, bool) {
    if tree.is_transition(lowered) {
        return (lowered, true);
    }

    (tree.with_transition(lowered, Transition::identity()), false)
}

/// What a slot is to show for a route.
struct Target {
    key: String,
    view: View,
    is_leaf: bool,
}

impl Target {
    fn at_depth(resolved: &ResolvedRoute, depth: usize) -> Self {
        if let Some(layer) = resolved.layers.get(depth) {
            return Self {
                key: format!("layout:{}", layer.id),
                view: layer.view.clone(),
                is_leaf: false,
            };
        }

        if depth == resolved.layers.len() {
            return Self {
                key: format!("leaf:{}", resolved.leaf_identity),
                view: resolved.leaf_view.clone(),
                is_leaf: true,
            };
        }

        Self {
            key: "empty".to_owned(),
            view: View::empty(),
            is_leaf: false,
        }
    }
}

/// Has the slot show what `resolved` says is at its depth.
pub(super) fn reconcile(
    tree: &TreeRef,
    slot: ElementId,
    shared: &SlotShared,
    resolved: &Rc<ResolvedRoute>,
    force_update: bool,
) {
    let is_same = {
        let shown = shared.shown.borrow();

        if !force_update && shown.page.is_some() && shown.generation == resolved.generation {
            return;
        }

        let target = Target::at_depth(resolved, shared.depth);

        shown
            .page
            .as_ref()
            .is_some_and(|page| page.key == target.key)
    };
    let target = Target::at_depth(resolved, shared.depth);

    if is_same {
        stay(tree, slot, shared, target, resolved);
    } else {
        change(tree, slot, shared, target, resolved);
    }

    shared.shown.borrow_mut().generation = resolved.generation;
    find_below(shared, resolved.position);
}

/// The page is for this route too: it is given what is new.
fn stay(
    tree: &TreeRef,
    slot: ElementId,
    shared: &SlotShared,
    target: Target,
    resolved: &Rc<ResolvedRoute>,
) {
    let Some(mut page) = shared.shown.borrow_mut().page.take() else {
        return;
    };

    shared.update_page(tree, slot, &mut page, target.view, resolved);
    page.first = page.first.min(resolved.position);
    page.last = resolved.position;

    shared.stage.borrow_mut().current = Some(page.element);

    let overdue = {
        let mut shown = shared.shown.borrow_mut();
        let overdue = shown.take_after(page.first);

        shown.page = Some(page);

        overdue
    };

    for page in overdue {
        shared.discard(tree, page);
    }
}

/// Goes to another page: one that was kept, where the history went back to it, or a new one.
fn change(
    tree: &TreeRef,
    slot: ElementId,
    shared: &SlotShared,
    target: Target,
    resolved: &Rc<ResolvedRoute>,
) {
    let position = resolved.position;
    let (old, returning, overdue) = {
        let mut shown = shared.shown.borrow_mut();
        let old = shown.page.take();
        let returning = shown
            .kept
            .iter()
            .rposition(|page| page.is_for(&target.key, position))
            .map(|at| shown.kept.remove(at));

        (old, returning, shown.take_after(position))
    };
    let is_first = old.is_none();
    let entered_from = shared.stage.borrow_mut().swipe.take_over();

    settle_slide(tree, shared);

    for page in overdue {
        shared.discard(tree, page);
    }

    let had_focus = shared.focus().is_some_and(|focus| {
        focus.focused().is_none()
            || old
                .as_ref()
                .is_some_and(|old| focus.contains_focus(old.element))
    });

    // What the old page made ends, or it is covered, before the new page is there.
    let old = old.map(|page| retire(tree, shared, page, position));
    let is_returning = returning.is_some();
    let mut page = match returning {
        Some(mut page) => {
            shared.stage.borrow_mut().call_back(page.element);
            shared.update_page(tree, slot, &mut page, target.view, resolved);
            matches_return(tree, page.element);
            page.last = position;

            page
        }
        None => {
            let page = shared.mount(tree, target, resolved);

            tree.attach(slot, page.element);

            page
        }
    };

    shared.stage.borrow_mut().current = Some(page.element);

    let swiped = entered_from.filter(|_| is_returning);

    move_pages(
        tree,
        slot,
        shared,
        old.as_ref(),
        &page,
        Move {
            direction: resolved.direction,
            is_still: is_first || resolved.in_place_only,
            swiped,
        },
    );

    tree.invalidate_layout(slot);

    let focused = page.focused.take();

    if let Some(OldPage {
        kept: Some(old), ..
    }) = old
    {
        shared.shown.borrow_mut().kept.push(old);
        limit(tree, shared);
    }

    shared.shown.borrow_mut().page = Some(page);

    if had_focus
        && let Some(focused) = focused.filter(|focused| can_have_focus(tree, *focused))
        && let Some(focus) = shared.focus()
    {
        focus.focus(Some(focused), false, false);
    }
}

/// A page that is no longer shown.
struct OldPage {
    element: ElementId,
    own_transition: bool,
    /// The page, where it is kept for Back.
    kept: Option<Page>,
}

/// Covers `page`, if Back can return to it from `position`, and else ends it.
fn retire(tree: &TreeRef, shared: &SlotShared, mut page: Page, position: usize) -> OldPage {
    let is_kept = page.first < position && shared.behavior().keep > 0;
    let (element, own_transition) = (page.element, page.own_transition);

    if is_kept {
        page.last = page.last.min(position - 1);
        shared.cover(tree, &mut page);
    } else {
        page.end();
    }

    OldPage {
        element,
        own_transition,
        kept: is_kept.then_some(page),
    }
}

/// How one page takes the place of another.
struct Move {
    direction: NavigationDirection,
    /// Nothing animates.
    is_still: bool,
    /// Where a swipe back left the page that goes.
    swiped: Option<LetGo>,
}

fn move_pages(
    tree: &TreeRef,
    slot: ElementId,
    shared: &SlotShared,
    old: Option<&OldPage>,
    page: &Page,
    how: Move,
) {
    let transition = shared.transition.borrow().clone();
    let animation = (!how.is_still)
        .then(|| {
            current_animation()
                .map(|animation| (*animation).clone())
                .or_else(|| shared.animation.borrow().clone())
                .or_else(|| transition.default_animation())
        })
        .flatten();
    let goes_back = how.direction == NavigationDirection::Back;
    // The one of the two that is over the other says how it moves, if it has a transition.
    let own_transition = if goes_back {
        old.is_some_and(|old| old.own_transition)
    } else {
        page.own_transition
    };
    let slides = matches!(transition, SlotTransition::PageSlide)
        && how.direction != NavigationDirection::Replace
        && !tree.is_reduced_motion(slot);

    // A page that a swipe moved goes on from there, however pages move here otherwise.
    let slide = match (how.swiped, &animation) {
        (Some(LetGo { at, speed }), _) => Some((at, settling(1.0 - at, speed))),
        (None, Some(animation)) if slides && !own_transition => Some((0.0, animation.clone())),
        _ => None,
    };

    if let Some(old) = old {
        let leaving = |above| Leaving {
            element: old.element,
            kept: old.kept.is_some(),
            above,
        };

        if let Some((start, animation)) = slide {
            let around = Surroundings::of(tree, slot);

            tree.transition_to_rest(page.element);

            {
                let mut stage = shared.stage.borrow_mut();

                stage.around = around;
                stage.slide = Some(Slide::new(leaving(false), goes_back, start, &animation));
            }

            return;
        }

        let resolved = transition.resolve(how.direction);

        if !old.own_transition {
            tree.set_transition(old.element, resolved);
        }

        // A page that has no motion is there until one with its own is over it, or gone from over it.
        let holds = slides && own_transition;
        let moves = old.own_transition || holds || resolved != Transition::identity();
        let exit = animation.as_ref().filter(|_| moves);

        if tree.start_leaving(old.element, exit) {
            let above = holds && goes_back;

            shared.stage.borrow_mut().leaving.push(leaving(above));

            if old.kept.is_none() {
                tree.end_subtree_scopes(old.element);
            }
        } else if old.kept.is_none() {
            tree.remove(old.element);
        }
    }

    let resolved = transition.resolve(how.direction);

    if !page.own_transition {
        tree.set_transition(page.element, resolved);
    }

    let moves = page.own_transition && !(slides && goes_back) || resolved != Transition::identity();

    tree.transition_to_rest(page.element);
    tree.transition_in(page.element, animation.as_ref().filter(|_| moves));
}

/// Ends a slide that is under way, as another change begins.
fn settle_slide(tree: &TreeRef, shared: &SlotShared) {
    let slide = shared.stage.borrow_mut().slide.take();

    if let Some(slide) = slide
        && !slide.from.kept
    {
        tree.remove(slide.from.element);
    }
}

/// Ends the pages that are the furthest back, where there are more than are kept.
fn limit(tree: &TreeRef, shared: &SlotShared) {
    let keep = shared.behavior().keep;
    let overdue: Vec<Page> = {
        let kept = &mut shared.shown.borrow_mut().kept;
        let over = kept.len().saturating_sub(keep);

        kept.drain(..over).collect()
    };

    for page in overdue {
        shared.discard(tree, page);
    }
}

impl Shown {
    /// Takes out the kept pages that Back does not come to from `position`.
    fn take_after(&mut self, position: usize) -> Vec<Page> {
        let (before, after) = std::mem::take(&mut self.kept)
            .into_iter()
            .partition(|page| page.first < position);

        self.kept = before;

        for page in &mut self.kept {
            page.last = page.last.min(position.saturating_sub(1));
        }

        after
    }
}

/// Notes the page that Back shows, if this slot is the one that changes with it and has the page.
fn find_below(shared: &SlotShared, position: usize) {
    let below = shared
        .shown
        .borrow()
        .kept
        .last()
        .filter(|page| page.last + 1 == position)
        .map(|page| page.element);

    shared.stage.borrow_mut().below = below;
}

/// Ends what the pages made, as the slot goes.
pub(super) fn end_pages(shared: &SlotShared) {
    let (page, kept) = {
        let mut shown = shared.shown.borrow_mut();

        (shown.page.take(), std::mem::take(&mut shown.kept))
    };

    for mut page in page.into_iter().chain(kept) {
        page.end();
    }
}
