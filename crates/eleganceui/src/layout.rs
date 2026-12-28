//! Layouts of your own in the DSL: `(MyLayout { .. }) { children }` for a [`ContainerLayout`] and
//! `(Cached(MyLayout { .. })) { children }` for a [`CachedLayout`].
//!
//! A block after a parenthesised expression takes the views of the block like any element does
//! ([`ChildrenExt`](crate::dsl::ChildrenExt)), or, where the expression is a layout, hands them to
//! [`container`]. The two are told apart by what the expression implements, in the expansion of
//! the macro (see [`LayoutArg`]), because a blanket `ChildrenExt` for every layout would clash with
//! the elements that are types of the UI layer.

use crate::dsl::{Children, ChildrenExt};
use elg_ui::{CachedLayout, ContainerLayout, View, cached_container, container};

/// Wraps a [`CachedLayout`] for `(Cached(MyLayout { .. })) { children }` in `elg!`.
pub struct Cached<L: CachedLayout>(pub L);

impl<L: CachedLayout> ChildrenExt<View> for Cached<L> {
    fn children(self, children: Children) -> View {
        cached_container(self.0, children.into_vec())
    }
}

/// The expression of `(expr) { children }` in `elg!`, which the expansion gives the children with
/// whichever of [`ChildrenOfElement`] and [`ChildrenOfLayout`] it implements.
#[doc(hidden)]
pub struct LayoutArg<T>(pub T);

/// An element that takes a block.
#[doc(hidden)]
pub trait ChildrenOfElement<Out> {
    fn elg_layout_children(self, children: Children) -> Out;
}

impl<T: ChildrenExt<Out>, Out> ChildrenOfElement<Out> for LayoutArg<T> {
    fn elg_layout_children(self, children: Children) -> Out {
        self.0.children(children)
    }
}

/// A layout that arranges the views of a block.
#[doc(hidden)]
pub trait ChildrenOfLayout {
    fn elg_layout_children(self, children: Children) -> View;
}

impl<T: ContainerLayout> ChildrenOfLayout for LayoutArg<T> {
    fn elg_layout_children(self, children: Children) -> View {
        container(self.0, children.into_vec())
    }
}
