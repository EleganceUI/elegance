//! Layouts of your own in the DSL: `(MyLayout { .. }) { children }` for a [`ContainerLayout`] and
//! `(Cached(MyLayout { .. })) { children }` for a [`CachedLayout`].
//!
//! A block after a parenthesised expression takes the views of the block like any element does
//! ([`ElgChildren`](crate::dsl::ElgChildren)), or, where the expression is a layout, hands them to
//! [`container`]. The two are told apart by what the expression implements, in the expansion of
//! the macro (see [`LayoutArg`]), because a blanket `ElgChildren` for every layout would clash with
//! the elements that are types of the UI layer.

use crate::dsl::ElgChildren;
use elg_ui::{CachedLayout, ContainerLayout, View, cached_container, container};

/// Wraps a [`CachedLayout`] for `(Cached(MyLayout { .. })) { children }` in `elg!`.
pub struct Cached<L: CachedLayout>(pub L);

impl<L: CachedLayout> ElgChildren for Cached<L> {
    type Out = View;

    fn elg_children(self, children: Vec<View>) -> View {
        cached_container(self.0, children)
    }
}

/// The expression of `(expr) { children }` in `elg!`, which the expansion gives the children with
/// whichever of [`ChildrenOfElement`] and [`ChildrenOfLayout`] it implements.
#[doc(hidden)]
pub struct LayoutArg<T>(pub T);

/// An element that takes a block.
#[doc(hidden)]
pub trait ChildrenOfElement {
    type Out;

    fn elg_layout_children(self, children: Vec<View>) -> Self::Out;
}

impl<T: ElgChildren> ChildrenOfElement for LayoutArg<T> {
    type Out = T::Out;

    fn elg_layout_children(self, children: Vec<View>) -> T::Out {
        self.0.elg_children(children)
    }
}

/// A layout that arranges the views of a block.
#[doc(hidden)]
pub trait ChildrenOfLayout {
    fn elg_layout_children(self, children: Vec<View>) -> View;
}

impl<T: ContainerLayout> ChildrenOfLayout for LayoutArg<T> {
    fn elg_layout_children(self, children: Vec<View>) -> View {
        container(self.0, children)
    }
}
