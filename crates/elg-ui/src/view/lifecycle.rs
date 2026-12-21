//! Running an action when a view appears and when it is gone.

use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_reactive::{current_scope_ref, on_scope_end, queue_lifecycle_action};
use std::cell::Cell;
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
}

// TODO(update): update in place (`ViewNode::update`): swap the actions that run as the view appears and goes, without
// running them again. Until then it is made again where its view changes.
impl ViewNode for Lifecycle {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = self.content.lower(context);
        let life = Rc::new(Life::default());
        let scope = current_scope_ref();

        let appearing = life.clone();
        let appear = self.appear.clone();

        // After the update that added the view, as its own: what the action starts, timers and
        // effects, ends with the view.
        queue_lifecycle_action(move || {
            // Removed before it got to appear. With a scope, `ScopeRef::run` ends it as well; this
            // is for a view that was made outside any scope.
            if appearing.gone.get() {
                return;
            }

            appearing.appeared.set(true);

            if let Some(appear) = appear {
                match &scope {
                    Some(scope) => {
                        scope.run(|| appear());
                    }
                    None => appear(),
                }
            }
        });

        let disappear = self.disappear.clone();

        // The scope ends when the view is gone: the action waits for the end of the update, and is
        // not run while the scope is torn down.
        on_scope_end(move || {
            life.gone.set(true);

            if life.appeared.get()
                && let Some(disappear) = disappear
            {
                queue_lifecycle_action(move || disappear());
            }
        });

        id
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
