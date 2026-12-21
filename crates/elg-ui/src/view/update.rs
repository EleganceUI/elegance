//! Updating in place: the elements that a view made are made to show another view of the same kind, and keep
//! what they hold (their state, the focus, the place of a screen reader), as SwiftUI updates a view.

use crate::environment::prop::Prop;
use crate::tree::{Change, ElementId, ElementKind, WeakTreeRef};
use crate::view::{LowerContext, View};
use elg_animation::{Animation, current_animation};
use elg_reactive::{Scope, State, effect, untrack};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Apply<K, T> = dyn Fn(&mut K, T, Option<&Animation>) -> Change;

/// A property of an element that follows a prop which can be swapped for another.
struct Binding<K, T: 'static> {
    prop: RefCell<Prop<T>>,
    apply: Rc<Apply<K, T>>,
    /// Whether a change of the value glides, in an animation that the change is made in.
    animated: bool,
    /// Rises when the prop is swapped: what the effect that follows the prop depends on, once there is one.
    swapped: Cell<Option<State<u64>>>,
}

impl LowerContext {
    /// Like [`bind`](Self::bind), and the binding is kept with the element under `name`, so that a view of its
    /// kind that updates it in place gives it a new prop ([`rebind`](Self::rebind)).
    ///
    /// Must be called while a scope is current, which owns the effect.
    pub fn bind_as<K: ElementKind, T: Clone + 'static>(
        &self,
        id: ElementId,
        name: &'static str,
        prop: Prop<T>,
        apply: impl Fn(&mut K, T) -> Change + 'static,
    ) {
        self.keep_bound(id, name, prop, false, move |kind, value, _| {
            apply(kind, value)
        });
    }

    /// Like [`bind_animated`](Self::bind_animated), and the binding is kept with the element under `name` (see
    /// [`bind_as`](Self::bind_as)).
    pub fn bind_animated_as<K: ElementKind, T: Clone + 'static>(
        &self,
        id: ElementId,
        name: &'static str,
        prop: Prop<T>,
        apply: impl Fn(&mut K, T, Option<&Animation>) -> Change + 'static,
    ) {
        self.keep_bound(id, name, prop, true, apply);
    }

    fn keep_bound<K: ElementKind, T: Clone + 'static>(
        &self,
        id: ElementId,
        name: &'static str,
        prop: Prop<T>,
        animated: bool,
        apply: impl Fn(&mut K, T, Option<&Animation>) -> Change + 'static,
    ) {
        let binding = Rc::new(Binding {
            prop: RefCell::new(prop.clone()),
            apply: Rc::new(apply),
            animated,
            swapped: Cell::new(None),
        });

        match prop.static_value() {
            // A value that does not change needs no effect until another prop takes its place.
            Some(value) => {
                let value = value.clone();

                self.tree
                    .update_kind::<K>(id, |kind| (binding.apply)(kind, value, None));
            }
            None => self.follow(id, &binding, true),
        }

        self.tree.keep_binding(id, name, binding);
    }

    /// Gives the property that the element binds under `name` (with [`bind_as`](Self::bind_as)) the prop `prop`.
    /// False where the element has no such binding, of a property of type `T` of an element of kind `K`.
    ///
    /// Must be called while the scope that owns the element's effects is current.
    pub fn rebind<K: ElementKind, T: Clone + PartialEq + 'static>(
        &self,
        id: ElementId,
        name: &'static str,
        prop: Prop<T>,
    ) -> bool {
        let Some(binding) = self
            .tree
            .binding(id, name)
            .and_then(|binding| binding.downcast::<Binding<K, T>>().ok())
        else {
            return false;
        };

        if *binding.prop.borrow() == prop {
            return true;
        }

        binding.prop.replace(prop);

        match binding.swapped.get() {
            Some(swapped) => swapped.set(swapped.peek() + 1),
            // The value glides from what it was, as a change that the element sees.
            None => self.follow(id, &binding, false),
        }

        true
    }

    /// Makes the effect that gives the element the value of the binding's prop, and of the props that take its
    /// place. The first value glides only if it is not `first`, the value the element starts with.
    fn follow<K: ElementKind, T: Clone + 'static>(
        &self,
        id: ElementId,
        binding: &Rc<Binding<K, T>>,
        first: bool,
    ) {
        let swapped = State::new(0_u64);

        binding.swapped.set(Some(swapped));

        let (binding, tree, environment) = (
            binding.clone(),
            self.tree.downgrade(),
            self.environment.clone(),
        );
        let starting = Cell::new(first);

        effect(move || {
            swapped.get();

            let prop = binding.prop.borrow().clone();
            let value = prop.get(&environment);

            follow_value(&tree, id, &binding, value, starting.replace(false));
        });
    }
}

/// Gives the element `value`, gliding to it where the binding glides and it is not the first.
fn follow_value<K: ElementKind, T: 'static>(
    tree: &WeakTreeRef,
    id: ElementId,
    binding: &Binding<K, T>,
    value: T,
    starting: bool,
) {
    let Some(tree) = tree.upgrade() else {
        return;
    };

    let animation = binding
        .animated
        .then(|| current_animation().or_else(|| tree.implicit_animation_of(id)))
        .flatten()
        .filter(|_| !starting);

    tree.update_kind::<K>(id, |kind| {
        (binding.apply)(kind, value, animation.as_deref())
    });
}

impl View {
    /// Makes `id`, the element that `old` made `depth` components inside the outermost it is, show this view: true
    /// where it does, as this view is the same as `old` or updates it in place (`ViewNode::update`); false where it
    /// has to be made again.
    ///
    /// Must be called while the scope that owns the effects of the element is current.
    pub(crate) fn update(
        &self,
        old: &View,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> bool {
        if self.same_as(old) {
            return true;
        }

        match (&self.node, &old.node) {
            (Some(node), Some(old)) => node.update(old.as_ref(), id, depth, context),
            _ => false,
        }
    }

    /// Makes `id`, a child of `parent` that `old` made, show this view: updated in place where it can be, and else
    /// made again in its place, in a scope of its own that ends with the new element.
    pub(crate) fn update_child(
        &self,
        old: &View,
        parent: ElementId,
        id: ElementId,
        context: &LowerContext,
    ) {
        if self.update(old, id, 0, context) {
            return;
        }

        let scope = Scope::new();
        let made = scope.run(|| untrack(|| self.lower(context)));

        context.tree().replace_child(parent, id, made);
        context.tree().own_scope(made, scope);
    }
}

/// Updates the one child of `id`, which `old` made, to show `new`; false where `id` has not one child.
pub(crate) fn update_only_child(
    new: &View,
    old: &View,
    id: ElementId,
    context: &LowerContext,
) -> bool {
    let children = context.tree().children(id);
    let [child] = children[..] else {
        return false;
    };

    new.update_child(old, id, child, context);

    true
}
