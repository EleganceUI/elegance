//! The view of `match` in `elg!`: the arm for a value, made again when the value is another.

use crate::view::foreach::ForEach;
use crate::view::update::UpdateOutcome;
use crate::view::{LowerContext, ViewNode};
use crate::{BasicView, ElementId, IntoView, Prop, View};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

/// The value whose arm is shown, and how many others were before it.
type Last<T> = Rc<RefCell<Option<(T, u64)>>>;

/// Shows what `arms` makes for the current `value`. When the value changes, that view and the state made in it go, and
/// the view for the new value is made.
pub struct Match<T> {
    value: Rc<dyn Fn() -> T>,
    arms: Rc<dyn Fn(&T) -> View>,
}

impl<T: Clone + PartialEq + 'static> Match<T> {
    pub fn new<V: IntoView>(
        value: impl Fn() -> T + 'static,
        arms: impl Fn(&T) -> V + 'static,
    ) -> Self {
        Self {
            value: Rc::new(value),
            arms: Rc::new(move |value| arms(value).into_view()),
        }
    }

    /// A list of the one arm, whose key is another for each other value than `last`.
    fn list(&self, last: Last<T>) -> View {
        let (value, arms) = (self.value.clone(), self.arms.clone());
        let items: Prop<Vec<(u64, T)>> = Prop::from_fn(move || {
            let current = value();
            let mut last = last.borrow_mut();
            let number = match &*last {
                Some((shown, number)) if *shown == current => *number,
                Some((_, number)) => number.wrapping_add(1),
                None => 0,
            };

            *last = Some((current.clone(), number));

            vec![(number, current)]
        });

        ForEach::new(items, |(number, _)| *number, move |(_, value)| arms(value))
            .of_a_choice()
            .into_view()
    }
}

/// What a match that is shown keeps: a view that takes its place goes on with the same value.
struct Shown<T> {
    last: Last<T>,
    list: RefCell<View>,
}

impl<T: Clone + PartialEq + 'static> ViewNode for Match<T> {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let last = Last::default();
        let list = self.list(last.clone());
        let id = list.lower(context);

        context.tree().keep_binding(
            id,
            "match",
            Rc::new(Shown {
                last,
                list: RefCell::new(list),
            }),
        );

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        // A view around a match can have made the same element, with more on it.
        if !old.as_any().is_some_and(<dyn Any>::is::<Self>) {
            return false;
        }

        let Some(shown) = context
            .tree()
            .binding(id, "match")
            .and_then(|shown| shown.downcast::<Shown<T>>().ok())
        else {
            return false;
        };
        let next = self.list(shown.last.clone());
        let before = shown.list.borrow().clone();
        let updated = matches!(
            next.update_outcome(&before, id, 0, context),
            UpdateOutcome::Updated
        );

        if updated {
            shown.list.replace(next);
        }

        updated
    }
}

impl<T: Clone + PartialEq + 'static> IntoView for Match<T> {
    fn into_view(self) -> View {
        View::new(self)
    }
}

impl<T: Clone + PartialEq + 'static> BasicView for Match<T> {}
