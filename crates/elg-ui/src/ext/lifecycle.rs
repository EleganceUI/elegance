//! The modifiers of when a view comes, changes and goes.

use crate::events::callback;
use crate::ext::ModifierFn;
use crate::view::View;
use crate::view::lifecycle::{Lifecycle, ObservedValue, OnChangeNode, OnChangeOptions};
use crate::view::task::{TaskContext, TaskIdNode, TaskNode};

/// What runs as a view appears, disappears or sees a value change, and tasks that end with it.
#[crate::modifier_family(add_lifecycle)]
pub trait LifecycleExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_lifecycle(self, modifier: impl ModifierFn) -> Out;

    /// Runs `action` after the update that added the view, before that update is drawn, as the
    /// view's own: timers and effects it starts end with the view. For a view in an `If` or a
    /// `ForEach` it is the time the branch or item is made, and for one in a lazy stack the time the
    /// stack builds it as it scrolls near.
    fn on_appear(self, action: impl FnMut() + 'static) -> Out {
        let action = callback::action(action);

        self.add_lifecycle(move |content| {
            View::new(Lifecycle {
                content,
                appear: Some(action),
                disappear: None,
            })
        })
    }

    /// Runs `action` once the view is gone: when its branch or item ended, or its window closed.
    /// Only for a view that appeared: one removed before its `on_appear` ran does neither.
    fn on_disappear(self, action: impl FnMut() + 'static) -> Out {
        let action = callback::action(action);

        self.add_lifecycle(move |content| {
            View::new(Lifecycle {
                content,
                appear: None,
                disappear: Some(action),
            })
        })
    }

    /// Runs `action(old, new)` on the UI thread whenever `value` changes while this view is
    /// mounted. Cleaned up automatically when the view's scope ends.
    fn on_change<V: ObservedValue>(
        self,
        value: V,
        action: impl FnMut(V::Value, V::Value) + 'static,
    ) -> Out {
        self.on_change_with(value, action, |options| options)
    }

    /// Like [`on_change`](Self::on_change), with [`OnChangeOptions`] (for example `initial: true`
    /// to fire once on mount).
    fn on_change_with<V: ObservedValue>(
        self,
        value: V,
        action: impl FnMut(V::Value, V::Value) + 'static,
        options: impl FnOnce(OnChangeOptions) -> OnChangeOptions,
    ) -> Out {
        let value = value.into_observed_prop();
        let action = callback::action_pair(action);
        let options = options(OnChangeOptions::default());

        self.add_lifecycle(move |content| {
            View::new(OnChangeNode {
                content,
                value,
                action,
                options,
            })
        })
    }

    /// Starts a view-scoped task when the view appears and cancels it automatically when the view
    /// disappears.
    fn task(self, work: impl FnMut(TaskContext) + 'static) -> Out {
        let work = callback::action_of(work);

        self.add_lifecycle(move |content| View::new(TaskNode { content, work }))
    }

    /// Like [`task`](Self::task), cancelling the active execution and starting a new one whenever
    /// `key` changes while the view is mounted.
    fn task_id<V: ObservedValue>(self, key: V, work: impl FnMut(TaskContext) + 'static) -> Out {
        let key = key.into_observed_prop();
        let work = callback::action_of(work);

        self.add_lifecycle(move |content| View::new(TaskIdNode { content, key, work }))
    }
}
