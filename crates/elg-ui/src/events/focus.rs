//! Keyboard focus of one window: which element keys go to first, the order Tab goes through, and
//! the views that follow whether focus is inside them.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::focus_place::FocusPlace;
use crate::events::target::EventTarget;
use crate::events::{EventHandler, FocusRole};
use crate::text::selection::SelectionSlot;
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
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

/// Calls `changed` when focus moves into or out of the scope.
struct Watch {
    scope: ElementId,
    changed: Rc<dyn Fn(bool)>,
    within: bool,
}

#[derive(Default)]
struct FocusState {
    focused: Option<ElementId>,
    visible: bool,
    navigated: bool,
    /// Where focus is, or was last: Tab goes on from there.
    place: Option<FocusPlace>,
    /// The revision of the tree's structure as the place was looked at.
    seen: u64,
    watches: Vec<Watch>,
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
            state: Rc::default(),
            selection: SelectionSlot::new(tree),
            tree: tree.downgrade(),
        }
    }

    /// The selected text of the window.
    pub fn selection(&self) -> &SelectionSlot {
        &self.selection
    }

    fn tree(&self) -> Option<TreeRef> {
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

    /// Whether the ring shows around the element `id`: it has focus, and the focus is not that of a
    /// press. It reads no tree, so a paint pass may ask it.
    pub(crate) fn ring_on(&self, id: ElementId) -> bool {
        let state = self.state.borrow();

        state.focused == Some(id) && state.visible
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

                if let Some(id) = element {
                    tree.invalidate_paint(id);
                }

                return true;
            }

            state.visible = visible;

            std::mem::replace(&mut state.focused, element)
        };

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
        let mut element = Some(focused);

        while let Some(id) = element {
            if id == scope {
                return true;
            }

            element = tree.parent(id);
        }

        false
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
        });
    }

    fn notify_watches(&self) {
        // Collected first, because what a callback changes may add or remove watches.
        let mut calls = Vec::new();
        let scopes: Vec<ElementId> = self
            .state
            .borrow()
            .watches
            .iter()
            .map(|w| w.scope)
            .collect();

        for (index, scope) in scopes.into_iter().enumerate() {
            let within = self.contains_focus(scope);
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

    /// Lets go of what belongs to elements that are no longer in the tree: focus, and the watches
    /// of scopes. Those that follow focus are told. Focus stays where it is if the element that had it was made again.
    pub fn release_gone(&self) {
        let Some(tree) = self.tree() else {
            return;
        };

        self.selection.release_gone();

        let gone_focus = {
            let mut state = self.state.borrow_mut();

            state.watches.retain(|watch| tree.contains(watch.scope));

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
            None => self.notify_watches(),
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
