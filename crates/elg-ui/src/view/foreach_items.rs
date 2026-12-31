//! A `ForEach` as `elg!` makes it, one part after the other: its items, what names an item, and the view of one.

use crate::environment::prop::{IntoProp, Prop};
use crate::view::IntoView;
use crate::view::foreach::{ForEach, IntoItemKey};
use elg_reactive::{Binding, Computed, State};
use std::rc::Rc;

/// What a `ForEach` of the DSL takes its items from, and the type of them.
pub trait IntoItems {
    type Item: Clone + PartialEq + 'static;

    fn into_items(self) -> Prop<Vec<Self::Item>>;
}

impl<T: Clone + PartialEq + 'static> IntoItems for Vec<T> {
    type Item = T;

    fn into_items(self) -> Prop<Vec<T>> {
        Prop::Value(self)
    }
}

impl<T: Clone + PartialEq + 'static> IntoItems for State<Vec<T>> {
    type Item = T;

    fn into_items(self) -> Prop<Vec<T>> {
        self.into_prop()
    }
}

impl<T: Clone + PartialEq + 'static> IntoItems for Computed<Vec<T>> {
    type Item = T;

    fn into_items(self) -> Prop<Vec<T>> {
        self.into_prop()
    }
}

impl<T: Clone + PartialEq + 'static> IntoItems for Binding<Vec<T>> {
    type Item = T;

    fn into_items(self) -> Prop<Vec<T>> {
        self.into_prop()
    }
}

impl<T: Clone + PartialEq + 'static> IntoItems for Prop<Vec<T>> {
    type Item = T;

    fn into_items(self) -> Prop<Vec<T>> {
        self
    }
}

/// `ForEach(items)` of the DSL, before it is told what names an item.
pub struct ForEachItems<T: 'static> {
    items: Prop<Vec<T>>,
}

/// `ForEach(items, id: ...)`, before it is told what is made of an item.
pub struct ForEachKeyed<T: 'static, K> {
    items: Prop<Vec<T>>,
    key: Rc<dyn Fn(&T) -> K>,
}

impl ForEach {
    /// DSL helper: `elg! { ForEach(items, id: ...) { item in ... } }`. It is here and no `ElgNew`, since what it makes
    /// depends on the items.
    #[doc(hidden)]
    pub fn elg_new<I: IntoItems>((items,): (I,)) -> ForEachItems<I::Item> {
        ForEachItems {
            items: items.into_items(),
        }
    }
}

#[crate::dot_helpers]
impl<T: Clone + PartialEq + 'static> ForEachItems<T> {
    /// What names an item among the others: a number or a text.
    pub fn id<K: IntoItemKey>(self, key: impl Fn(&T) -> K + 'static) -> ForEachKeyed<T, K> {
        ForEachKeyed {
            items: self.items,
            key: Rc::new(key),
        }
    }
}

#[crate::dot_helpers]
impl<T: Clone + PartialEq + 'static, K: IntoItemKey + 'static> ForEachKeyed<T, K> {
    /// The view of an item, from the block of the DSL: `ForEach(xs, id: ...) { x in ... }`.
    pub fn elg_content<V: IntoView>(self, content: impl Fn(&T) -> V + 'static) -> ForEach {
        let key = self.key;

        ForEach::new(self.items, move |item| key(item), content)
    }
}
