//! Keyboard focus of one window: which element keys go to first, the order Tab goes through,
//! focus traps and scopes, focus visibility, and the views that follow whether focus is inside them.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::focus_place::FocusPlace;
use crate::events::target::EventTarget;
use crate::events::{EventHandler, FocusRole};
use crate::floating::floating_layer::FloatingLayer;
use crate::text::selection::SelectionSlot;
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use elg_reactive::{State, untrack, without_scope};
use std::cell::RefCell;
use std::rc::Rc;

/// What the platform's text input is told while an element takes text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextInputState {
    pub secure: bool,
    /// A rectangle in the window, and where the caret is across it.
    pub area: Option<(elg_geometry::Rect, f32)>,
}

/// The focus of the window the views below are in. Views that follow it, as `focused` does, are
/// not tied to it where none is set.
pub struct FocusKey;

impl EnvironmentKey for FocusKey {
    type Value = Option<FocusManager>;

    const NAME: &'static str = "elg.focus";

    fn default_value(_: &EnvironmentValues) -> Option<FocusManager> {
        None
    }
}

/// Whether the window's active focus should show a keyboard focus indicator.
///
/// By default, reads reactively from [`FocusKey`] (true for Tab navigation and programmatic
/// keyboard focus, false for pointer clicks or when nothing is focused).
pub struct FocusVisibleKey;

impl EnvironmentKey for FocusVisibleKey {
    type Value = bool;

    const NAME: &'static str = "elg.focus_visible";

    fn default_value(environment: &EnvironmentValues) -> bool {
        environment
            .get::<FocusKey>()
            .is_some_and(|focus| focus.focus_visible())
    }
}

/// The nearest enclosing focus scope handle, set by `.focus_scope(...)`.
pub struct FocusScopeKey;

impl EnvironmentKey for FocusScopeKey {
    type Value = Option<FocusHandle>;

    const NAME: &'static str = "elg.focus_scope";

    fn default_value(_: &EnvironmentValues) -> Option<FocusHandle> {
        None
    }
}

/// Calls `changed` when focus (or visible focus) moves into or out of `scope`.
struct Watch {
    scope: ElementId,
    changed: Rc<dyn Fn(bool)>,
    within: bool,
    visible_only: bool,
}

/// An active focus trap registered on the window's [`FocusManager`].
struct TrapEntry {
    token: u64,
    scope: ElementId,
    before: Option<SavedFocus>,
}

struct FocusState {
    root: Option<ElementId>,
    focused: Option<ElementId>,
    visible: bool,
    navigated: bool,
    /// Reactive mirror of `focused.is_some() && visible`. Disposed on drop.
    visible_state: State<bool>,
    /// Reactive mirror of `focused`. Disposed on drop.
    focused_state: State<Option<ElementId>>,
    /// Where focus is, or was last: Tab goes on from there.
    place: Option<FocusPlace>,
    /// The revision of the tree's structure as the place was looked at.
    seen: u64,
    watches: Vec<Watch>,
    /// Active focus traps, oldest first.
    traps: Vec<TrapEntry>,
    next_trap_token: u64,
}

impl FocusState {
    fn new() -> Self {
        Self {
            root: None,
            focused: None,
            visible: false,
            navigated: false,
            visible_state: without_scope(|| State::new(false)),
            focused_state: without_scope(|| State::new(None)),
            place: None,
            seen: 0,
            watches: Vec::new(),
            traps: Vec::new(),
            next_trap_token: 1,
        }
    }
}

impl Drop for FocusState {
    fn drop(&mut self) {
        self.visible_state.dispose();
        self.focused_state.dispose();
    }
}

/// Where the focus of a window was at some moment, to give it back: see [`FocusManager::save`].
#[derive(Debug, Clone)]
pub struct SavedFocus {
    focused: Option<ElementId>,
    place: Option<FocusPlace>,
    visible: bool,
}

impl SavedFocus {
    /// Whether the ring showed, as for who uses the keyboard.
    pub(crate) fn shows(&self) -> bool {
        self.visible
    }

    /// Whether nothing had focus, or something in `scope`.
    pub(crate) fn is_nowhere_or_in(&self, scope: ElementId) -> bool {
        self.focused.is_none() || self.place.as_ref().is_some_and(|place| place.is_in(scope))
    }
}

#[derive(Default)]
struct FocusHandleInner {
    focus: Option<FocusManager>,
    scope: Option<ElementId>,
    saved: Option<SavedFocus>,
}

/// A handle for programmatic focus traversal, inspection, saving, and restoration.
///
/// A `FocusHandle` can be created with [`FocusHandle::new`] and attached to a view subtree via
/// `.focus_scope_with(|o| o.handle(handle))`, obtained from a [`FocusManager`] via
/// [`FocusManager::handle`], or read from the environment via [`FocusHandle::from_environment`].
#[derive(Clone, Default)]
pub struct FocusHandle {
    inner: Rc<RefCell<FocusHandleInner>>,
}

impl FocusHandle {
    /// Creates an unbound focus handle to pass to `.focus_scope_with`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a window-level handle backed by `focus`.
    pub fn from_manager(focus: FocusManager) -> Self {
        Self {
            inner: Rc::new(RefCell::new(FocusHandleInner {
                focus: Some(focus),
                scope: None,
                saved: None,
            })),
        }
    }

    /// Returns the nearest enclosing focus scope handle from [`FocusScopeKey`], or else a
    /// window-level handle from [`FocusKey`].
    pub fn from_environment(environment: &EnvironmentValues) -> Option<Self> {
        if let Some(scope_handle) = environment.get::<FocusScopeKey>() {
            return Some(scope_handle);
        }

        environment.get::<FocusKey>().map(Self::from_manager)
    }

    pub(crate) fn attach(&self, focus: Option<FocusManager>, scope: ElementId) {
        let mut inner = self.inner.borrow_mut();

        inner.focus = focus;
        inner.scope = Some(scope);
    }

    pub(crate) fn detach(&self, scope: ElementId) {
        let mut inner = self.inner.borrow_mut();

        if inner.scope == Some(scope) {
            inner.scope = None;
        }
    }

    pub(crate) fn set_saved(&self, saved: Option<SavedFocus>) {
        self.inner.borrow_mut().saved = saved;
    }

    pub(crate) fn same_handle(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }

    /// Whether this handle is connected to a live window focus manager (and live scope, if bound).
    pub fn is_attached(&self) -> bool {
        let inner = self.inner.borrow();
        let Some(focus) = &inner.focus else {
            return false;
        };

        match inner.scope {
            Some(scope) => focus.tree().is_some_and(|tree| tree.contains(scope)),
            None => focus.tree().is_some(),
        }
    }

    /// The underlying window [`FocusManager`], if attached.
    pub fn focus_manager(&self) -> Option<FocusManager> {
        self.inner.borrow().focus.clone()
    }

    /// The element id of the scope this handle is bound to, if any.
    pub fn scope(&self) -> Option<ElementId> {
        self.inner.borrow().scope
    }

    /// Moves focus to the first focusable element in this scope (or window), showing the focus ring.
    pub fn focus(&self) -> bool {
        self.focus_first()
    }

    /// Moves focus to the first focusable element in this scope (or the active window stops).
    pub fn focus_first(&self) -> bool {
        let (focus, scope) = {
            let inner = self.inner.borrow();

            (inner.focus.clone(), inner.scope)
        };
        let Some(focus) = focus else {
            return false;
        };

        match scope {
            Some(scope) => focus.focus_first(scope),
            None => focus.focus_first_active(),
        }
    }

    /// Moves focus to the last focusable element in this scope (or the active window stops).
    pub fn focus_last(&self) -> bool {
        let (focus, scope) = {
            let inner = self.inner.borrow();

            (inner.focus.clone(), inner.scope)
        };
        let Some(focus) = focus else {
            return false;
        };

        match scope {
            Some(scope) => focus.focus_last(scope),
            None => focus.focus_last_active(),
        }
    }

    /// Moves focus forward to the next stop in this scope (or the active window stops), wrapping around.
    pub fn focus_next(&self) -> bool {
        let (focus, scope) = {
            let inner = self.inner.borrow();

            (inner.focus.clone(), inner.scope)
        };
        let Some(focus) = focus else {
            return false;
        };

        match scope {
            Some(scope) => focus.focus_next_in(scope),
            None => focus.focus_next(),
        }
    }

    /// Moves focus backward to the previous stop in this scope (or the active window stops), wrapping around.
    pub fn focus_previous(&self) -> bool {
        let (focus, scope) = {
            let inner = self.inner.borrow();

            (inner.focus.clone(), inner.scope)
        };
        let Some(focus) = focus else {
            return false;
        };

        match scope {
            Some(scope) => focus.focus_previous_in(scope),
            None => focus.focus_previous(),
        }
    }

    /// Clears keyboard focus in the window.
    pub fn clear(&self) -> bool {
        let Some(focus) = self.focus_manager() else {
            return false;
        };

        focus.clear()
    }

    /// Whether focus is currently inside this handle's scope (or anywhere in the window if unbound).
    pub fn contains_focus(&self) -> bool {
        let (focus, scope) = {
            let inner = self.inner.borrow();

            (inner.focus.clone(), inner.scope)
        };
        let Some(focus) = focus else {
            return false;
        };

        match scope {
            Some(scope) => focus.contains_focus(scope),
            None => focus.focused().is_some(),
        }
    }

    /// Whether keyboard focus is currently visible inside this scope (or anywhere in the window if
    /// unbound to a scope). A tracked reactive read.
    pub fn focus_visible(&self) -> bool {
        let (focus, scope) = {
            let inner = self.inner.borrow();

            (inner.focus.clone(), inner.scope)
        };
        let Some(focus) = focus else {
            return false;
        };

        match scope {
            Some(scope) => focus.is_focus_visible_in(scope),
            None => focus.focus_visible(),
        }
    }

    /// Saves the current window focus and stores it on this handle for [`Self::restore_saved`].
    pub fn save(&self) -> Option<SavedFocus> {
        let focus = self.focus_manager()?;
        let saved = focus.save();

        self.inner.borrow_mut().saved = Some(saved.clone());

        Some(saved)
    }

    /// Restores focus to `saved`.
    pub fn restore(&self, saved: &SavedFocus) -> bool {
        let Some(focus) = self.focus_manager() else {
            return false;
        };

        focus.restore(saved)
    }

    /// Restores focus to the snapshot last saved on this handle (either via [`Self::save`] or
    /// automatically when an attached focus scope/trap activated).
    pub fn restore_saved(&self) -> bool {
        let (focus, saved) = {
            let inner = self.inner.borrow();

            (inner.focus.clone(), inner.saved.clone())
        };
        let (Some(focus), Some(saved)) = (focus, saved) else {
            return false;
        };

        focus.restore(&saved)
    }
}

/// The keyboard focus of one window. Copies share it. It does not keep the tree alive. Focus is nowhere once the element
/// that had it is gone, unless that was made again, and Tab goes on from where it was.
#[derive(Clone)]
pub struct FocusManager {
    state: Rc<RefCell<FocusState>>,
    selection: SelectionSlot,
    tree: WeakTreeRef,
}

impl FocusManager {
    pub fn new(tree: &TreeRef) -> Self {
        Self {
            state: Rc::new(RefCell::new(FocusState::new())),
            selection: SelectionSlot::new(tree),
            tree: tree.downgrade(),
        }
    }

    /// Sets the root element of the window for window-wide programmatic traversal.
    pub fn set_root(&self, root: ElementId) {
        self.state.borrow_mut().root = Some(root);
    }

    /// Returns a window-level [`FocusHandle`] backed by this manager.
    pub fn handle(&self) -> FocusHandle {
        FocusHandle::from_manager(self.clone())
    }

    /// The selected text of the window.
    pub fn selection(&self) -> &SelectionSlot {
        &self.selection
    }

    pub(crate) fn tree(&self) -> Option<TreeRef> {
        self.tree.upgrade()
    }

    /// The element that has focus, if it is still in the tree.
    pub fn focused(&self) -> Option<ElementId> {
        let focused = self.state.borrow().focused?;

        self.tree()?.contains(focused).then_some(focused)
    }

    /// Whether the focus ring shows: for focus that came by the keyboard or from the app, and not
    /// for the focus of a press.
    pub fn ring_visible(&self) -> bool {
        self.state.borrow().visible
    }

    /// Whether an element currently has focus and the keyboard focus ring should be visible.
    ///
    /// This is a tracked reactive read: views and `Prop` closures calling it update automatically
    /// when focus visibility transitions between keyboard and pointer interaction.
    pub fn focus_visible(&self) -> bool {
        self.state.borrow().visible_state.get()
    }

    /// Whether keyboard focus is currently inside `scope` and should show a focus indicator.
    ///
    /// This is a tracked reactive read.
    pub fn is_focus_visible_in(&self, scope: ElementId) -> bool {
        let (visible_state, focused_state) = {
            let state = self.state.borrow();

            (state.visible_state, state.focused_state)
        };
        let visible = visible_state.get();
        let focused = focused_state.get();

        visible && focused.is_some() && self.contains_focus(scope)
    }

    /// Sets whether the keyboard focus ring is visible on the currently focused element.
    /// Returns whether visibility changed.
    pub fn set_focus_visible(&self, visible: bool) -> bool {
        let Some(focused) = self.focused() else {
            return false;
        };
        let navigated = self.state.borrow().navigated;

        self.focus(Some(focused), visible, navigated)
    }

    /// Clears keyboard focus in the window.
    pub fn clear(&self) -> bool {
        self.focus(None, false, false)
    }

    /// Whether the ring shows around the element `id`: it has focus, and the focus is not that of a
    /// press. It reads no tree, so a paint pass may ask it.
    pub(crate) fn ring_on(&self, id: ElementId) -> bool {
        let state = self.state.borrow();

        state.focused == Some(id) && state.visible
    }

    /// Non-reactive check of whether an element is focused with visible keyboard ring.
    fn focus_visible_now(&self) -> bool {
        let state = self.state.borrow();

        state.focused.is_some() && state.visible
    }

    /// Synchronizes the reactive focus states after a mutation, outside any borrow of `self.state`.
    fn sync_reactive(&self) {
        let (visible_state, focused_state, focused, visible) = {
            let state = self.state.borrow();
            let focused = state
                .focused
                .filter(|id| self.tree().is_some_and(|tree| tree.contains(*id)));

            (
                state.visible_state,
                state.focused_state,
                focused,
                focused.is_some() && state.visible,
            )
        };

        focused_state.set(focused);
        visible_state.set(visible);
    }

    /// Whether focus last came by Tab, and not by a press or from the app.
    pub fn navigated(&self) -> bool {
        self.state.borrow().navigated
    }

    /// Whether the element that has focus takes text input.
    pub fn accepts_text_input(&self) -> bool {
        let Some(tree) = self.tree() else {
            return false;
        };

        self.focused()
            .and_then(|focused| tree.event_target(focused))
            .is_some_and(|target| target.accepts_text_input())
    }

    /// How the platform's text input is to be, if the element that has focus takes text input: for
    /// a secret or not, and where the text is.
    pub fn text_input(&self) -> Option<TextInputState> {
        let tree = self.tree()?;
        let target = tree.event_target(self.focused()?)?;

        target.accepts_text_input().then(|| TextInputState {
            secure: target.secure_text_input(),
            area: target.text_input_area(),
        })
    }

    /// Gives focus to `element`, or to nothing, and tells the handlers that lost and gained it.
    /// `visible` shows the focus ring, and `navigated` says it came by Tab. Returns whether
    /// anything changed that a frame has to show. An element that has no handler of events cannot
    /// have focus.
    pub fn focus(&self, element: Option<ElementId>, visible: bool, navigated: bool) -> bool {
        let Some(tree) = self.tree() else {
            return false;
        };

        let gained = match element {
            Some(id) => match tree.event_target(id) {
                Some(target) => Some(target),
                None => return false,
            },
            None => None,
        };

        if element.is_none() {
            self.note_place();
        }

        let place = element.map(|id| FocusPlace::of(&tree, id));
        let previous = {
            let mut state = self.state.borrow_mut();

            if place.is_some() {
                state.place = place;
                state.seen = tree.revisions().0;
            }

            state.navigated = navigated;

            if state.focused == element {
                // Only whether the ring shows can differ.
                if std::mem::replace(&mut state.visible, visible) == visible {
                    return false;
                }

                drop(state);

                self.sync_reactive();

                if let Some(id) = element {
                    tree.invalidate_paint(id);
                }

                self.notify_watches();

                return true;
            }

            state.visible = visible;

            std::mem::replace(&mut state.focused, element)
        };

        self.sync_reactive();

        // The focus is already the new one, so handlers that look at it see it.
        if let Some(id) = previous {
            tree.invalidate_paint(id);

            if let Some(target) = tree.event_target(id) {
                self.tell(&tree, &target, false);
            }
        }

        if let Some(target) = &gained {
            tree.invalidate_paint(target.id());

            // A handler told that it lost focus can have moved it again.
            if self.state.borrow().focused == Some(target.id()) {
                self.tell(&tree, target, true);
            }
        }

        self.notify_watches();

        true
    }

    /// Looks again at where the element that has focus is, as what is around it changes.
    pub(crate) fn note_place(&self) {
        if let (Some(tree), Some(focused)) = (self.tree(), self.focused()) {
            let place = FocusPlace::of(&tree, focused);
            let mut state = self.state.borrow_mut();

            state.place = Some(place);
            state.seen = tree.revisions().0;
        }
    }

    /// Whether nothing has focus, and it was in `scope` last.
    pub(crate) fn was_last_in(&self, scope: ElementId) -> bool {
        self.focused().is_none()
            && self
                .state
                .borrow()
                .place
                .as_ref()
                .is_some_and(|place| place.is_in(scope))
    }

    /// `pressed` was pressed, which takes no focus. Tab goes on from there if it is in another part of the window than
    /// where focus was, and else from where that was: a press beside a field is still a press near it.
    pub(crate) fn pressed_beside(&self, pressed: ElementId) {
        let Some(tree) = self.tree() else {
            return;
        };
        let mut part = pressed;

        while !holds_stop(&tree, part) {
            let Some(around) = tree.parent(part) else {
                return;
            };

            part = around;
        }

        let near = self
            .state
            .borrow()
            .place
            .as_ref()
            .is_some_and(|place| place.is_in(part));

        if !near {
            let place = FocusPlace::of(&tree, pressed);

            self.state.borrow_mut().place = Some(place);
        }
    }

    /// The topmost active focus trap scope, if any is currently mounted and visible.
    pub fn active_trap(&self) -> Option<ElementId> {
        let tree = self.tree()?;

        self.state
            .borrow()
            .traps
            .iter()
            .rev()
            .find(|entry| is_active_scope(&tree, entry.scope))
            .map(|entry| entry.scope)
    }

    /// Registers an active focus trap on `scope`. Returns a token for [`Self::pop_trap`].
    pub(crate) fn push_trap(&self, scope: ElementId, before: Option<SavedFocus>) -> u64 {
        let mut state = self.state.borrow_mut();
        let token = state.next_trap_token;

        state.next_trap_token += 1;
        state.traps.push(TrapEntry {
            token,
            scope,
            before,
        });

        token
    }

    /// Removes the focus trap registered under `token`, optionally restoring focus if it was
    /// inside (or held by) `scope`.
    pub(crate) fn pop_trap(
        &self,
        token: u64,
        scope: ElementId,
        restore: bool,
        fallback_before: Option<&SavedFocus>,
    ) -> bool {
        let (removed, is_covered) = {
            let mut state = self.state.borrow_mut();
            let removed = state
                .traps
                .iter()
                .position(|entry| entry.token == token)
                .map(|index| state.traps.remove(index));
            let is_covered = state.traps.iter().any(|later| later.token > token);

            (removed, is_covered)
        };

        let Some(entry) = removed else {
            return false;
        };

        let own_before = entry.before.as_ref().or(fallback_before);

        // If a newer trap opened from inside this one, pass along our saved focus so dismissing
        // the inner trap restores outside this closed scope rather than into a gone element.
        if let Some(own) = own_before {
            let mut state = self.state.borrow_mut();

            for later in &mut state.traps {
                if later.token > token
                    && let Some(later_before) = &mut later.before
                    && later_before.is_nowhere_or_in(scope)
                {
                    *later_before = own.clone();
                }
            }
        }

        if !restore {
            return false;
        }

        let had_focus = match self.focused() {
            Some(_) => self.contains_focus(scope),
            None => !is_covered,
        };

        if had_focus && let Some(before) = own_before {
            return self.give_back(before);
        }

        false
    }

    /// Restores focus to `saved` when a non-trapping focus scope unmounts while holding focus.
    pub(crate) fn restore_scope_if_focused(
        &self,
        scope: ElementId,
        saved: Option<&SavedFocus>,
    ) -> bool {
        let Some(saved) = saved else {
            return false;
        };
        let had_focus = match self.focused() {
            Some(_) => self.contains_focus(scope),
            None => self.was_last_in(scope),
        };

        had_focus && self.give_back(saved)
    }

    fn effective_root(&self, tree: &TreeRef) -> Option<ElementId> {
        if let Some(root) = self.state.borrow().root
            && tree.contains(root)
        {
            return Some(root);
        }

        let seed = self.focused().or_else(|| self.active_trap())?;
        let mut top = seed;

        while let Some(parent) = tree.parent(top) {
            top = parent;
        }

        Some(top)
    }

    /// The stops that Tab and [`Self::focus_next`] / [`Self::focus_previous`] traverse right now,
    /// respecting any modal sheet in front and any active focus trap.
    pub fn active_stops(&self) -> Vec<ElementId> {
        let Some(tree) = self.tree() else {
            return Vec::new();
        };
        let Some(root) = self.effective_root(&tree) else {
            return Vec::new();
        };
        let in_front = FloatingLayer::of_window(&tree, root)
            .map(|layer| layer.in_front())
            .unwrap_or_default();
        let trap = self.active_trap();

        if !in_front.is_empty() {
            if let Some(trap_scope) = trap
                && in_front
                    .iter()
                    .any(|panel| is_descendant(&tree, trap_scope, *panel))
            {
                return self.order(trap_scope);
            }

            return in_front
                .into_iter()
                .flat_map(|panel| self.order(panel))
                .collect();
        }

        if let Some(trap_scope) = trap {
            return self.order(trap_scope);
        }

        self.order(root)
    }

    /// The one of the stops `order` that Tab goes to, or Tab with Shift: that after the one that has focus, or after the
    /// place where focus was last. It goes on at the other end.
    pub(crate) fn next(&self, order: &[ElementId], forward: bool) -> Option<ElementId> {
        let edge = if forward { order.first() } else { order.last() }.copied()?;
        let current = self
            .focused()
            .and_then(|focused| order.iter().position(|id| *id == focused));

        if let Some(index) = current {
            let step = if forward { 1 } else { order.len() - 1 };

            return Some(order[(index + step) % order.len()]);
        }

        let place = self.state.borrow().place.clone();
        let next = place
            .zip(self.tree())
            .and_then(|(place, tree)| place.next(&tree, order, forward));

        Some(next.unwrap_or(edge))
    }

    fn move_in(&self, order: &[ElementId], forward: bool) -> bool {
        let Some(next) = self.next(order, forward) else {
            return false;
        };

        self.go_to(next, true)
    }

    /// Gives focus to `element` with the ring, and scrolls it into sight.
    pub(crate) fn go_to(&self, element: ElementId, navigated: bool) -> bool {
        let moved = self.focus(Some(element), true, navigated);

        moved | self.reveal_focused()
    }

    /// Scrolls what has focus into sight: the caret of a text that keeps it, and else all of the view.
    pub(crate) fn reveal_focused(&self) -> bool {
        let (Some(tree), Some(focused)) = (self.tree(), self.focused()) else {
            return false;
        };
        // Tab selected all of a text, and that is what is shown then.
        let caret = tree
            .event_target(focused)
            .filter(|_| !self.navigated())
            .and_then(|target| target.caret());

        match caret {
            Some(caret) => tree.reveal_rect(focused, caret),
            None => tree.reveal(focused),
        }
    }

    /// Moves focus forward to the next active stop (respecting focus traps and sheets), showing
    /// the focus ring and scrolling the element into view.
    pub fn focus_next(&self) -> bool {
        self.move_in(&self.active_stops(), true)
    }

    /// Moves focus backward to the previous active stop (respecting focus traps and sheets),
    /// showing the focus ring and scrolling the element into view.
    pub fn focus_previous(&self) -> bool {
        self.move_in(&self.active_stops(), false)
    }

    /// Moves focus forward to the next stop inside `scope`, wrapping around.
    pub fn focus_next_in(&self, scope: ElementId) -> bool {
        self.move_in(&self.order(scope), true)
    }

    /// Moves focus backward to the previous stop inside `scope`, wrapping around.
    pub fn focus_previous_in(&self, scope: ElementId) -> bool {
        self.move_in(&self.order(scope), false)
    }

    /// Focuses the first focusable stop inside `scope`, showing the focus ring and scrolling it
    /// into view.
    pub fn focus_first(&self, scope: ElementId) -> bool {
        let order = self.order(scope);
        let Some(first) = order.first().copied() else {
            return false;
        };

        self.go_to(first, false)
    }

    /// Focuses the last focusable stop inside `scope`, showing the focus ring and scrolling it
    /// into view.
    pub fn focus_last(&self, scope: ElementId) -> bool {
        let order = self.order(scope);
        let Some(last) = order.last().copied() else {
            return false;
        };

        self.go_to(last, false)
    }

    fn focus_first_active(&self) -> bool {
        let order = self.active_stops();
        let Some(first) = order.first().copied() else {
            return false;
        };

        self.go_to(first, false)
    }

    fn focus_last_active(&self) -> bool {
        let order = self.active_stops();
        let Some(last) = order.last().copied() else {
            return false;
        };

        self.go_to(last, false)
    }

    /// Where focus is now, to [give it back](Self::give_back) after something else had it, as a sheet.
    pub fn save(&self) -> SavedFocus {
        self.note_place();

        let state = self.state.borrow();

        SavedFocus {
            focused: self.focused(),
            place: state.place.clone(),
            visible: state.visible,
        }
    }

    /// Puts focus where it was as it was saved. Where the element that had it is gone, and was not made again, focus is
    /// nowhere, and Tab goes on from there.
    pub fn give_back(&self, saved: &SavedFocus) -> bool {
        let Some(tree) = self.tree() else {
            return false;
        };
        let element = saved.focused.and_then(|focused| {
            if tree.contains(focused) {
                return can_have_focus(&tree, focused).then_some(focused);
            }

            saved.place.as_ref()?.made_again(&tree)
        });
        let changed = self.focus(element, element.is_some() && saved.visible, false);

        if element.is_none() {
            self.state.borrow_mut().place = saved.place.clone();
        }

        changed
    }

    /// Restores focus to a previously [saved](Self::save) position. Alias for [`Self::give_back`].
    pub fn restore(&self, saved: &SavedFocus) -> bool {
        self.give_back(saved)
    }

    /// Puts focus into `scope`, which opened in front of what had it: to what asked for it itself, or else to the first
    /// field for text. Where there is none it goes to the first thing that takes it, if the ring `shows`, as for who uses
    /// the keyboard; and it is nowhere for who does not, where a key would do something that nothing says it would.
    pub(crate) fn move_into(&self, scope: ElementId, shows: bool) {
        if self.contains_focus(scope) {
            return;
        }

        let Some(tree) = self.tree() else {
            return;
        };
        let order = self.order(scope);
        let field = order.iter().copied().find(|id| {
            tree.event_target(*id)
                .is_some_and(|target| target.accepts_text_input())
        });
        let first = order.first().copied().filter(|_| shows);

        self.focus(field.or(first), shows, false);
    }

    fn tell(&self, tree: &TreeRef, target: &EventTarget, focused: bool) {
        if target.focus(focused).redraw {
            tree.invalidate_paint(target.id());
        }
    }

    /// Whether the element that has focus is `scope` or inside it.
    pub fn contains_focus(&self, scope: ElementId) -> bool {
        let (Some(tree), Some(focused)) = (self.tree(), self.focused()) else {
            return false;
        };

        is_descendant(&tree, focused, scope)
    }

    /// The first element in `scope`, inside it in tree order and then the scope itself, that can
    /// take focus.
    pub fn first_focusable(&self, scope: ElementId) -> Option<ElementId> {
        let tree = self.tree()?;
        if tree.is_hidden(scope) {
            return None;
        }
        let mut inside = tree.active_children(scope);

        inside.reverse();

        while let Some(id) = inside.pop() {
            if tree.is_hidden(id) {
                continue;
            }

            let target = tree.event_target(id);

            if target
                .as_ref()
                .is_some_and(|target| target.focus_role() == FocusRole::Blocks)
            {
                continue;
            }

            if target.is_some_and(|target| is_stop(&tree, id, &target)) {
                return Some(id);
            }

            inside.extend(tree.active_children(id).into_iter().rev());
        }

        let target = tree.event_target(scope)?;

        is_stop(&tree, scope, &target).then_some(scope)
    }

    /// Calls `changed` with true when focus moves into `scope` and with false when it moves out.
    pub fn watch(&self, scope: ElementId, changed: impl Fn(bool) + 'static) {
        let within = self.contains_focus(scope);

        self.state.borrow_mut().watches.push(Watch {
            scope,
            changed: Rc::new(changed),
            within,
            visible_only: false,
        });
    }

    /// Calls `changed` with true when keyboard-visible focus enters `scope` (or becomes visible while
    /// inside `scope`) and with false when focus leaves `scope` or switches to non-visible focus.
    pub fn watch_visible(&self, scope: ElementId, changed: impl Fn(bool) + 'static) {
        let within = untrack(|| self.contains_focus(scope) && self.focus_visible_now());

        self.state.borrow_mut().watches.push(Watch {
            scope,
            changed: Rc::new(changed),
            within,
            visible_only: true,
        });
    }

    fn notify_watches(&self) {
        // Collected first, because what a callback changes may add or remove watches.
        let mut calls = Vec::new();
        let watched: Vec<(ElementId, bool)> = self
            .state
            .borrow()
            .watches
            .iter()
            .map(|w| (w.scope, w.visible_only))
            .collect();
        let visible = self.focus_visible_now();

        for (index, (scope, visible_only)) in watched.into_iter().enumerate() {
            let within = if visible_only {
                visible && self.contains_focus(scope)
            } else {
                self.contains_focus(scope)
            };
            let mut state = self.state.borrow_mut();

            if let Some(watch) = state.watches.get_mut(index)
                && watch.within != within
            {
                watch.within = within;

                calls.push((watch.changed.clone(), within));
            }
        }

        for (changed, within) in calls {
            changed(within);
        }
    }

    /// Lets go of what belongs to elements that are no longer in the tree: focus, active traps, and
    /// the watches of scopes. Those that follow focus are told. Focus stays where it is if the
    /// element that had it was made again.
    pub fn release_gone(&self) {
        let Some(tree) = self.tree() else {
            return;
        };

        self.selection.release_gone();

        let gone_focus = {
            let mut state = self.state.borrow_mut();

            state.watches.retain(|watch| tree.contains(watch.scope));
            state.traps.retain(|entry| tree.contains(entry.scope));

            match state.focused {
                Some(focused) if !tree.contains(focused) => {
                    state.focused = None;

                    true
                }
                _ => false,
            }
        };

        if !gone_focus {
            // What is around what has focus can go together with it next time, and is told from what is there now.
            if self.state.borrow().seen != tree.revisions().0 {
                self.note_place();
            }

            return;
        }

        let (place, visible) = {
            let state = self.state.borrow();

            (state.place.clone(), state.visible)
        };

        match place.and_then(|place| place.made_again(&tree)) {
            Some(again) => {
                self.focus(Some(again), visible, false);
            }
            None => {
                self.sync_reactive();
                self.notify_watches();
            }
        }
    }

    /// The elements Tab goes through, in tree order, found in one walk of the tree below `root`.
    pub fn order(&self, root: ElementId) -> Vec<ElementId> {
        let mut order = Vec::new();

        if let Some(tree) = self.tree() {
            collect_order(&tree, root, false, &mut order);
        }

        order
    }
}

/// Whether `id` is `ancestor` or a descendant of `ancestor`.
fn is_descendant(tree: &TreeRef, id: ElementId, ancestor: ElementId) -> bool {
    let mut current = Some(id);

    while let Some(node) = current {
        if node == ancestor {
            return true;
        }

        current = tree.parent(node);
    }

    false
}

/// Whether `scope` is currently in `tree`, not hidden, and not inside an exiting or hidden ancestor.
fn is_active_scope(tree: &TreeRef, scope: ElementId) -> bool {
    if !tree.contains(scope) || tree.is_hidden(scope) {
        return false;
    }

    let mut inner = scope;

    while let Some(parent) = tree.parent(inner) {
        if tree.is_hidden(parent) || !tree.active_children(parent).contains(&inner) {
            return false;
        }

        inner = parent;
    }

    true
}

/// Whether the element is a stop of its own: a view that can take focus, or a scope with nothing
/// inside it that can.
pub(crate) fn is_stop(tree: &TreeRef, id: ElementId, target: &EventTarget) -> bool {
    if tree.is_hidden(id) {
        return false;
    }

    match target.focus_role() {
        FocusRole::Scope => !tree
            .active_children(id)
            .into_iter()
            .any(|child| holds_stop(tree, child)),
        _ => target.focusable(),
    }
}

/// Whether the element can have focus where it is: it is a [stop](is_stop), and nothing that it is in is hidden, is on
/// its way out, or keeps what is inside it out of focus.
pub(crate) fn can_have_focus(tree: &TreeRef, id: ElementId) -> bool {
    let Some(target) = tree.event_target(id) else {
        return false;
    };
    let blocks = |id| {
        tree.event_target(id)
            .is_some_and(|target| target.focus_role() == FocusRole::Blocks)
    };

    if !is_stop(tree, id, &target) || blocks(id) {
        return false;
    }

    let mut inner = id;

    while let Some(around) = tree.parent(inner) {
        if blocks(around) || !tree.active_children(around).contains(&inner) {
            return false;
        }

        inner = around;
    }

    true
}

/// Whether the element, or something inside it, can take focus.
fn holds_stop(tree: &TreeRef, id: ElementId) -> bool {
    if tree.is_hidden(id) {
        return false;
    }

    let own = tree
        .event_target(id)
        .is_some_and(|target| target.focus_role() == FocusRole::Scope || target.focusable());

    own || tree
        .active_children(id)
        .into_iter()
        .any(|child| holds_stop(tree, child))
}

/// Adds the stops at or below `id`, in tree order, to `order`. A scope is a stop only when
/// nothing inside it is, which the walk learns from what it finds, and not by asking the scope,
/// which would walk what is inside it again for each scope around it. Nothing inside what blocks
/// focus is a stop, though what could be one still counts for the scopes around it.
///
/// Returns whether the element or something inside it can take focus.
fn collect_order(tree: &TreeRef, id: ElementId, blocked: bool, order: &mut Vec<ElementId>) -> bool {
    if tree.is_hidden(id) {
        return false;
    }

    let target = tree.event_target(id);
    let role = target.as_ref().map(EventTarget::focus_role);
    let blocked = blocked || role == Some(FocusRole::Blocks);
    let scope = role == Some(FocusRole::Scope);
    let focusable = !scope && target.as_ref().is_some_and(EventTarget::focusable);

    if focusable && !blocked {
        order.push(id);
    }

    let mut inner = false;

    for child in tree.active_children(id) {
        inner |= collect_order(tree, child, blocked, order);
    }

    if scope && !inner && !blocked {
        // Nothing inside was a stop, so the scope is one, at its place in tree order.
        order.push(id);
    }

    focusable || scope || inner
}

/// The handler of `.focused(binding)`: it follows focus, and is not focusable itself.
pub(crate) struct FocusScopeHandler;

impl EventHandler for FocusScopeHandler {
    fn focus_role(&self) -> FocusRole {
        FocusRole::Scope
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        other
            .as_any_handler()
            .is_some_and(|other| other.is::<Self>())
    }
}
