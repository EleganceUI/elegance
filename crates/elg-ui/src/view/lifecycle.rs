//! Running an action when a view appears and when it is gone.

use crate::tree::ElementId;
use crate::view::update::UpdateOutcome;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_reactive::{current_scope_ref, on_scope_end, queue_lifecycle_action};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What a view that appears and goes does, kept by the node.
struct Lifecycle {
    content: View,
    appear: Option<Rc<dyn Fn()>>,
    disappear: Option<Rc<dyn Fn()>>,
}

/// Where a view is in its life: it appears once the update that made it is over, and is gone with
/// the scope it was made in.
#[derive(Default)]
struct Life {
    appeared: Cell<bool>,
    gone: Cell<bool>,
    appear: RefCell<Option<Rc<dyn Fn()>>>,
    disappear: RefCell<Option<Rc<dyn Fn()>>>,
}

impl ViewNode for Lifecycle {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = self.content.lower(context);
        let life = Rc::new(Life {
            appeared: Cell::new(false),
            gone: Cell::new(false),
            appear: RefCell::new(self.appear.clone()),
            disappear: RefCell::new(self.disappear.clone()),
        });
        let scope = current_scope_ref();

        context.tree().add_component(id, life.clone());

        let appearing = life.clone();

        // After the update that added the view, as its own: what the action starts, timers and
        // effects, ends with the view.
        queue_lifecycle_action(move || {
            // Removed before it got to appear. With a scope, `ScopeRef::run` ends it as well; this
            // is for a view that was made outside any scope.
            if appearing.gone.get() {
                return;
            }

            appearing.appeared.set(true);

            let appear = appearing.appear.borrow().clone();

            if let Some(appear) = appear {
                match &scope {
                    Some(scope) => {
                        scope.run(|| appear());
                    }
                    None => appear(),
                }
            }
        });

        // The scope ends when the view is gone: the action waits for the end of the update, and is
        // not run while the scope is torn down.
        on_scope_end(move || {
            life.gone.set(true);

            let disappear = life.disappear.borrow().clone();

            if life.appeared.get()
                && let Some(disappear) = disappear
            {
                queue_lifecycle_action(move || disappear());
            }
        });

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> UpdateOutcome {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Lifecycle>()) else {
            return UpdateOutcome::Failed;
        };

        let Some(life) = context
            .tree()
            .component(id, depth)
            .and_then(|entry| entry.downcast::<Life>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        match self
            .content
            .update_outcome(&old.content, id, depth + 1, context)
        {
            UpdateOutcome::Updated => {
                *life.appear.borrow_mut() = self.appear.clone();
                *life.disappear.borrow_mut() = self.disappear.clone();

                UpdateOutcome::Updated
            }
            UpdateOutcome::Replaced(made) => {
                *life.appear.borrow_mut() = self.appear.clone();
                *life.disappear.borrow_mut() = self.disappear.clone();
                context.tree().add_component(made, life);

                UpdateOutcome::Replaced(made)
            }
            UpdateOutcome::Failed => UpdateOutcome::Failed,
        }
    }
}

/// Actions for when a view appears and when it goes.
#[crate::dot_helpers]
pub trait LifecycleExt: IntoView + Sized {
    /// Runs `action` after the update that added the view, before that update is drawn, as the
    /// view's own: timers and effects it starts end with the view. For a view in an `If` or a
    /// `ForEach` it is the time the branch or item is made, and for one in a lazy stack the time the
    /// stack builds it as it scrolls near.
    fn on_appear(self, action: impl FnMut() + 'static) -> View {
        View::new(Lifecycle {
            content: self.into_view(),
            appear: Some(crate::events::callback::action(action)),
            disappear: None,
        })
    }

    /// Runs `action` once the view is gone: when its branch or item ended, or its window closed.
    /// Only for a view that appeared: one removed before its `on_appear` ran does neither.
    fn on_disappear(self, action: impl FnMut() + 'static) -> View {
        View::new(Lifecycle {
            content: self.into_view(),
            appear: None,
            disappear: Some(crate::events::callback::action(action)),
        })
    }
}

impl<V: IntoView> LifecycleExt for V {}
