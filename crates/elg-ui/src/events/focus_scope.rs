//! Focus scopes, focus traps, focus visibility observation, and focus ring styling modifiers.

use crate::controls::control::IntoBinding;
use crate::environment::EnvironmentValues;
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::{IntoProp, Prop};
use crate::events::focus::{FocusHandle, FocusKey, FocusManager, FocusScopeKey, SavedFocus};
use crate::events::focus_ring::{FocusRingKey, FocusRingStyle};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::tree::{ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{Binding, State, effect, on_scope_end, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Configuration for [`FocusExt::focus_scope_with`].
#[derive(Clone)]
pub struct FocusScopeOptions {
    /// Whether Tab / Shift+Tab traversal is trapped inside this scope.
    pub trap: Prop<bool>,
    /// Whether mounting or activating the scope moves focus inside it when focus is outside.
    pub auto_focus: bool,
    /// Whether unmounting or deactivating the scope restores focus to where it was previously.
    pub restore_focus: bool,
    /// Optional handle to bind to this scope for programmatic traversal and restoration.
    pub handle: Option<FocusHandle>,
}

impl Default for FocusScopeOptions {
    fn default() -> Self {
        Self {
            trap: false.into_prop(),
            auto_focus: false,
            restore_focus: true,
            handle: None,
        }
    }
}

#[crate::dot_helpers]
impl FocusScopeOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether Tab / Shift+Tab traversal is trapped inside this scope.
    pub fn trap(mut self, trap: impl IntoProp<bool>) -> Self {
        self.trap = trap.into_prop();

        self
    }

    /// Whether mounting or activating the scope moves focus inside it when focus is outside.
    pub fn auto_focus(mut self, auto_focus: bool) -> Self {
        self.auto_focus = auto_focus;

        self
    }

    /// Whether unmounting or deactivating the scope restores focus to where it was before.
    pub fn restore_focus(mut self, restore_focus: bool) -> Self {
        self.restore_focus = restore_focus;

        self
    }

    /// Binds `handle` to this scope so callers can traverse or restore focus programmatically.
    pub fn handle(mut self, handle: FocusHandle) -> Self {
        self.handle = Some(handle);

        self
    }
}

/// Configuration for [`FocusExt::focus_trap_with`].
#[derive(Clone)]
pub struct FocusTrapOptions {
    /// Whether activating the trap moves focus inside it when focus is outside (default `true`).
    pub auto_focus: bool,
    /// Whether deactivating or unmounting the trap restores previous focus (default `true`).
    pub restore_focus: bool,
    /// Optional handle to bind to this trap scope for programmatic traversal and restoration.
    pub handle: Option<FocusHandle>,
}

impl Default for FocusTrapOptions {
    fn default() -> Self {
        Self {
            auto_focus: true,
            restore_focus: true,
            handle: None,
        }
    }
}

#[crate::dot_helpers]
impl FocusTrapOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether activating the trap moves focus inside it when focus is outside.
    pub fn auto_focus(mut self, auto_focus: bool) -> Self {
        self.auto_focus = auto_focus;

        self
    }

    /// Whether deactivating or unmounting the trap restores previous focus.
    pub fn restore_focus(mut self, restore_focus: bool) -> Self {
        self.restore_focus = restore_focus;

        self
    }

    /// Binds `handle` to this trap scope so callers can traverse or restore focus programmatically.
    pub fn handle(mut self, handle: FocusHandle) -> Self {
        self.handle = Some(handle);

        self
    }
}

/// Pass-through element marking the subtree root of a focus scope or focus trap.
struct FocusScopeElement {
    trapping: bool,
}

impl FocusScopeElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for FocusScopeElement {
    fn name(&self) -> &'static str {
        "FocusScope"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        if self.trapping {
            out.property("focus_trap", "active");
        }
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        Self::content(layout, id)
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

struct FocusScopeShared {
    focus: Option<FocusManager>,
    id: ElementId,
    trap: RefCell<Prop<bool>>,
    environment: RefCell<EnvironmentValues>,
    auto_focus: Cell<bool>,
    restore_focus: Cell<bool>,
    trap_token: Cell<Option<u64>>,
    saved: RefCell<Option<SavedFocus>>,
    initial_mount: Cell<bool>,
    handle: RefCell<FocusHandle>,
    swapped: State<u64>,
}

impl FocusScopeShared {
    fn sync_active(&self, active: bool) {
        let initial = self.initial_mount.replace(false);
        let Some(focus) = &self.focus else {
            return;
        };

        if active {
            if self.trap_token.get().is_some() {
                return;
            }

            let before = if initial {
                self.saved.borrow().clone().unwrap_or_else(|| focus.save())
            } else {
                let saved = focus.save();

                *self.saved.borrow_mut() = Some(saved.clone());

                saved
            };

            self.handle.borrow().set_saved(Some(before.clone()));

            let token = focus.push_trap(self.id, Some(before.clone()));

            self.trap_token.set(Some(token));

            if let Some(tree) = focus.tree() {
                tree.with_kind_mut(self.id, |element: &mut FocusScopeElement| {
                    element.trapping = true;
                });
            }

            if self.auto_focus.get() {
                focus.move_into(self.id, before.shows());
            } else if !focus.contains_focus(self.id) {
                focus.focus(None, false, false);
            }
        } else if let Some(token) = self.trap_token.take() {
            if let Some(tree) = focus.tree() {
                tree.with_kind_mut(self.id, |element: &mut FocusScopeElement| {
                    element.trapping = false;
                });
            }

            let saved = self.saved.borrow_mut().take();

            focus.pop_trap(token, self.id, self.restore_focus.get(), saved.as_ref());
        } else if initial && self.auto_focus.get() {
            let shows = self.saved.borrow().as_ref().is_some_and(SavedFocus::shows);

            focus.move_into(self.id, shows);
        }
    }

    fn teardown(&self) {
        if let Some(focus) = &self.focus {
            let saved = self.saved.borrow_mut().take();

            if let Some(token) = self.trap_token.take() {
                focus.pop_trap(token, self.id, self.restore_focus.get(), saved.as_ref());
            } else if self.restore_focus.get() {
                focus.restore_scope_if_focused(self.id, saved.as_ref());
            }
        }

        self.handle.borrow().detach(self.id);
    }
}

struct FocusScopeNode {
    content: View,
    options: FocusScopeOptions,
}

impl ViewNode for FocusScopeNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let focus = untrack(|| context.environment().get::<FocusKey>());
        // Capture prior focus before lowering content, because a child may ask for focus on mount.
        let initial_saved = focus.as_ref().map(FocusManager::save);
        let id = context.tree().insert(FocusScopeElement { trapping: false });
        let scope_handle = self.options.handle.clone().unwrap_or_default();

        scope_handle.attach(focus.clone(), id);
        scope_handle.set_saved(initial_saved.clone());

        let mut child_env = context.environment().clone();

        child_env.set::<FocusScopeKey>(Some(scope_handle.clone()));

        crate::view::update::watch_owned_children(context, id);

        let content = self
            .content
            .lower_owned(&context.with_environment(child_env));

        context.tree().attach(id, content);

        let shared = Rc::new(FocusScopeShared {
            focus,
            id,
            trap: RefCell::new(self.options.trap.clone()),
            environment: RefCell::new(context.environment().clone()),
            auto_focus: Cell::new(self.options.auto_focus),
            restore_focus: Cell::new(self.options.restore_focus),
            trap_token: Cell::new(None),
            saved: RefCell::new(initial_saved),
            initial_mount: Cell::new(true),
            handle: RefCell::new(scope_handle),
            swapped: State::new(0),
        });

        context
            .tree()
            .keep_binding(id, "focus_scope", shared.clone());

        let end_shared = shared.clone();

        on_scope_end(move || end_shared.teardown());

        effect(move || {
            shared.swapped.get();

            let active = shared.trap.borrow().get(&shared.environment.borrow());

            shared.sync_active(active);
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
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<FocusScopeNode>())
        else {
            return false;
        };
        let Some(shared) = context
            .tree()
            .binding(id, "focus_scope")
            .and_then(|shared| shared.downcast::<FocusScopeShared>().ok())
        else {
            return false;
        };

        let new_focus = untrack(|| context.environment().get::<FocusKey>());

        if shared.focus.is_some() != new_focus.is_some() {
            return false;
        }

        if let Some(new_handle) = &self.options.handle {
            let current = shared.handle.borrow().clone();

            if !current.same_handle(new_handle) {
                current.detach(id);
                new_handle.attach(shared.focus.clone(), id);
                new_handle.set_saved(shared.saved.borrow().clone());
                *shared.handle.borrow_mut() = new_handle.clone();
            }
        }

        *shared.trap.borrow_mut() = self.options.trap.clone();
        *shared.environment.borrow_mut() = context.environment().clone();
        shared.auto_focus.set(self.options.auto_focus);
        shared.restore_focus.set(self.options.restore_focus);
        shared.swapped.set(shared.swapped.peek() + 1);

        let mut child_env = context.environment().clone();

        child_env.set::<FocusScopeKey>(Some(shared.handle.borrow().clone()));

        crate::view::update::update_only_child(
            &self.content,
            &old.content,
            id,
            &context.with_environment(child_env),
        )
    }
}

/// Pass-through element observing keyboard focus visibility within its subtree.
struct FocusVisibleElement;

impl FocusVisibleElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for FocusVisibleElement {
    fn name(&self) -> &'static str {
        "FocusVisible"
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        Self::content(layout, id)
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

struct FocusVisibleShared {
    binding: Cell<Binding<bool>>,
    focus: Option<FocusManager>,
}

struct FocusVisibleNode {
    content: View,
    is_visible: Binding<bool>,
}

impl ViewNode for FocusVisibleNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let focus = untrack(|| context.environment().get::<FocusKey>());
        let id = context.tree().insert(FocusVisibleElement);

        crate::view::update::watch_owned_children(context, id);

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        let shared = Rc::new(FocusVisibleShared {
            binding: Cell::new(self.is_visible),
            focus: focus.clone(),
        });

        context
            .tree()
            .keep_binding(id, "focus_visible", shared.clone());

        if let Some(focus) = focus {
            let initial = untrack(|| focus.is_focus_visible_in(id));

            shared.binding.get().set(initial);
            focus.watch_visible(id, move |visible| shared.binding.get().set(visible));
        }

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
            .and_then(|old| old.downcast_ref::<FocusVisibleNode>())
        else {
            return false;
        };
        let Some(shared) = context
            .tree()
            .binding(id, "focus_visible")
            .and_then(|shared| shared.downcast::<FocusVisibleShared>().ok())
        else {
            return false;
        };

        let new_focus = untrack(|| context.environment().get::<FocusKey>());

        if shared.focus.is_some() != new_focus.is_some() {
            return false;
        }

        shared.binding.set(self.is_visible);

        if let Some(focus) = &shared.focus {
            let visible = untrack(|| focus.is_focus_visible_in(id));

            shared.binding.get().set(visible);
        }

        crate::view::update::update_only_child(&self.content, &old.content, id, context)
    }
}

/// Focus scopes, focus traps, keyboard focus visibility observation, and focus ring styling.
#[doc(alias = "focus_scope")]
#[doc(alias = "focus_trap")]
#[doc(alias = "focus_ring")]
#[crate::dot_helpers]
pub trait FocusExt: IntoView + Sized {
    /// Marks this view subtree as a focus scope: provides a [`FocusHandle`] via [`FocusScopeKey`]
    /// and restores previous focus on unmount if focus is inside the scope.
    fn focus_scope(self) -> View {
        self.focus_scope_with(|options| options)
    }

    /// Marks this view subtree as a focus scope with customized [`FocusScopeOptions`].
    fn focus_scope_with(
        self,
        options: impl FnOnce(FocusScopeOptions) -> FocusScopeOptions,
    ) -> View {
        View::new(FocusScopeNode {
            content: self.into_view(),
            options: options(FocusScopeOptions::default()),
        })
    }

    /// Traps Tab / Shift+Tab traversal inside this view while `active` is true, moving focus
    /// into the subtree on activation and restoring previous focus on deactivation or dismissal.
    fn focus_trap(self, active: impl IntoProp<bool>) -> View {
        self.focus_trap_with(active, |options| options)
    }

    /// Traps Tab / Shift+Tab traversal inside this view while `active` is true, with customized
    /// [`FocusTrapOptions`].
    fn focus_trap_with(
        self,
        active: impl IntoProp<bool>,
        options: impl FnOnce(FocusTrapOptions) -> FocusTrapOptions,
    ) -> View {
        let trap_options = options(FocusTrapOptions::default());

        View::new(FocusScopeNode {
            content: self.into_view(),
            options: FocusScopeOptions {
                trap: active.into_prop(),
                auto_focus: trap_options.auto_focus,
                restore_focus: trap_options.restore_focus,
                handle: trap_options.handle,
            },
        })
    }

    /// Tracks whether keyboard focus is inside this view and should show a focus ring (true for
    /// Tab or programmatic keyboard focus, false for pointer clicks or when unfocused).
    fn focus_visible(self, is_visible: impl IntoBinding<bool>) -> View {
        View::new(FocusVisibleNode {
            content: self.into_view(),
            is_visible: is_visible.into_binding(),
        })
    }

    /// Overrides focus ring styling for this view and its descendants, merging any set fields
    /// over the outer [`FocusRingStyle`].
    fn focus_ring(self, style: impl IntoProp<FocusRingStyle>) -> View {
        let style = style.into_prop();

        self.environment::<FocusRingKey>(Prop::from_environment(move |environment| {
            environment
                .get::<FocusRingKey>()
                .merged_with(style.get(environment))
        }))
    }

    /// Overrides focus ring styling with customized [`FocusRingStyle`] builder options:
    /// `.focus_ring(color: ..., width: ..., offset: ..., corner_radius: ...)` in `elg!`.
    fn focus_ring_with(self, style: impl FnOnce(FocusRingStyle) -> FocusRingStyle) -> View {
        self.focus_ring(style(FocusRingStyle::default()))
    }
}

impl<V: IntoView> FocusExt for V {}
