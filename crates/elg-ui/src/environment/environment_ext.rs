//! Setting a value of the environment for a view and what is inside it.

use crate::environment::prop::{IntoProp, Prop};
use crate::environment::system::{LayoutDirectionKey, ReducedMotionKey};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::ext::ModifierFn;
use crate::tree::ElementId;
use crate::view::update::UpdateOutcome;
use crate::view::{LowerContext, View, ViewNode};
use elg_reactive::{State, effect};
use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

pub(crate) struct EnvironmentSet {
    pub(crate) content: View,
    pub(crate) set: Rc<dyn Fn(&mut EnvironmentValues)>,
}

struct EnvironmentSetSlot {
    environment: EnvironmentValues,
}

impl ViewNode for EnvironmentSet {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let mut environment = context.environment().clone();

        (self.set)(&mut environment);

        let id = self
            .content
            .lower(&context.with_environment(environment.clone()));

        context
            .tree()
            .add_component(id, Rc::new(EnvironmentSetSlot { environment }));

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> UpdateOutcome {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<EnvironmentSet>())
        else {
            return UpdateOutcome::Failed;
        };

        // An opaque `EnvironmentModifier` can write arbitrary keys, so only update in place when
        // the modifier closure itself is unchanged.
        if !Rc::ptr_eq(&self.set, &old.set) {
            return UpdateOutcome::Failed;
        }

        let Some(slot) = context
            .tree()
            .component(id, depth)
            .and_then(|entry| entry.downcast::<EnvironmentSetSlot>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        let outcome = self.content.update_outcome(
            &old.content,
            id,
            depth + 1,
            &context.with_environment(slot.environment.clone()),
        );

        if let UpdateOutcome::Replaced(made) = outcome {
            context.tree().add_component(made, slot);
        }

        outcome
    }
}

struct KeyedSlot<K: EnvironmentKey> {
    value: Rc<RefCell<Prop<K::Value>>>,
    outside: Rc<RefCell<EnvironmentValues>>,
    environment: EnvironmentValues,
    swapped: State<u64>,
    target: Rc<Cell<ElementId>>,
    innermost_tree_flag: Rc<Cell<bool>>,
}

pub(crate) struct KeyedEnvironment<K: EnvironmentKey> {
    pub(crate) content: View,
    pub(crate) value: Prop<K::Value>,
    pub(crate) _key: PhantomData<K>,
}

/// Keeps `Tree` element-level layout direction and reduced-motion flags synchronized with
/// `KeyedEnvironment` overrides so layout passes and transitions see subtree modifiers.
fn attach_tree_env_sync<K: EnvironmentKey>(
    context: &LowerContext,
    environment: &EnvironmentValues,
    target: Rc<Cell<ElementId>>,
    innermost: Rc<Cell<bool>>,
) {
    let is_direction = TypeId::of::<K>() == TypeId::of::<LayoutDirectionKey>();
    let is_reduced = TypeId::of::<K>() == TypeId::of::<ReducedMotionKey>();

    if !is_direction && !is_reduced {
        return;
    }

    let id = target.get();
    let is_inner = if is_direction {
        !context.tree().has_layout_direction(id)
    } else {
        !context.tree().has_reduced_motion(id)
    };
    innermost.set(is_inner);

    let tree = context.tree().downgrade();
    let env = environment.clone();
    let first = Cell::new(true);

    effect(move || {
        let Some(tree) = tree.upgrade() else {
            return;
        };

        if is_direction {
            let dir = env.get::<LayoutDirectionKey>();
            let id = target.get();
            if innermost.get() {
                let changed = tree.replace_layout_direction(id, Some(dir));
                if !first.replace(false) && changed {
                    tree.invalidate_layout_subtree(id);
                }
            }
        } else {
            let reduced = env.get::<ReducedMotionKey>();
            let id = target.get();
            if innermost.get() {
                tree.replace_reduced_motion(id, Some(reduced));
            }
            let _ = first.replace(false);
        }
    });
}

impl<K: EnvironmentKey> ViewNode for KeyedEnvironment<K> {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let value = Rc::new(RefCell::new(self.value.clone()));
        let outside = Rc::new(RefCell::new(context.environment().clone()));
        let swapped = State::new(0_u64);

        let mut environment = context.environment().clone();
        let (read_value, read_outside) = (value.clone(), outside.clone());

        environment.set::<K>(Prop::from_fn(move || {
            swapped.get();

            let outside = read_outside.borrow();

            read_value.borrow().get(&outside)
        }));

        let id = self
            .content
            .lower(&context.with_environment(environment.clone()));
        let target = Rc::new(Cell::new(id));
        let innermost_tree_flag = Rc::new(Cell::new(false));

        attach_tree_env_sync::<K>(
            context,
            &environment,
            target.clone(),
            innermost_tree_flag.clone(),
        );

        let slot = Rc::new(KeyedSlot::<K> {
            value,
            outside,
            environment,
            swapped,
            target,
            innermost_tree_flag,
        });

        context.tree().add_component(id, slot);

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> UpdateOutcome {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<KeyedEnvironment<K>>())
        else {
            return UpdateOutcome::Failed;
        };

        let Some(slot) = context
            .tree()
            .component(id, depth)
            .and_then(|entry| entry.downcast::<KeyedSlot<K>>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        *slot.value.borrow_mut() = self.value.clone();
        *slot.outside.borrow_mut() = context.environment().clone();
        slot.swapped.set(slot.swapped.peek() + 1);

        let outcome = self.content.update_outcome(
            &old.content,
            id,
            depth + 1,
            &context.with_environment(slot.environment.clone()),
        );

        if let UpdateOutcome::Replaced(made) = outcome {
            slot.target.set(made);
            if TypeId::of::<K>() == TypeId::of::<LayoutDirectionKey>() {
                let is_inner = !context.tree().has_layout_direction(made);
                slot.innermost_tree_flag.set(is_inner);
                if is_inner {
                    let dir = slot.environment.get::<LayoutDirectionKey>();
                    context.tree().replace_layout_direction(made, Some(dir));
                }
            } else if TypeId::of::<K>() == TypeId::of::<ReducedMotionKey>() {
                let is_inner = !context.tree().has_reduced_motion(made);
                slot.innermost_tree_flag.set(is_inner);
                if is_inner {
                    let reduced = slot.environment.get::<ReducedMotionKey>();
                    context.tree().replace_reduced_motion(made, Some(reduced));
                }
            }
            context.tree().add_component(made, slot);
        }

        outcome
    }
}

/// A modifier of an app's own that changes what the view and everything inside it inherit: the font,
/// the foreground and the like.
pub trait EnvironmentModifier: 'static {
    /// Sets values for everything inside, in `values`, a copy of the environment from outside the
    /// view. Called when the view is mounted.
    fn apply(&self, values: &mut EnvironmentValues);
}

/// The modifier that sets the value of `K` in the environment of a view.
pub(crate) fn environment_value<K: EnvironmentKey>(
    value: impl IntoProp<K::Value>,
) -> impl ModifierFn {
    let value = value.into_prop();

    move |content: View| {
        View::new(KeyedEnvironment::<K> {
            content,
            value,
            _key: PhantomData,
        })
    }
}
