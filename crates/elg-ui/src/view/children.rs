//! The views that an element is given in its block, as a value that a component takes.

use crate::ext::BasicView;
use crate::layout::container::container;
use crate::stacks::VStackLayout;
use crate::tree::ElementId;
use crate::view::update::UpdateOutcome;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use std::any::Any;

/// The views written in the block of an element.
///
/// A component that has a prop `children: Children` takes a block, and puts the views where it writes
/// `{ children }`, as if they were written there:
///
/// ```ignore
/// #[component]
/// fn Card(title: String, children: Children) -> impl IntoView {
///     elg! {
///         VStack(spacing: 10) {
///             Text(title)
///             { children }
///         }
///     }
/// }
///
/// elg! { Card(title: "Members") { Text("Ada") Text("Grace") } }
/// ```
///
/// A component made without a block has none. Where it is not in a block it is one view, which stacks them
/// in a column when there are several.
#[derive(Clone, Default)]
pub struct Children(Vec<View>);

impl Children {
    pub fn new() -> Self {
        Self::default()
    }

    /// The children that the nodes of a block are. The children that a component was given are not a view
    /// inside the block: they are views of it, for the layout around it to place.
    #[doc(hidden)]
    pub fn of_block<const N: usize>(nodes: [View; N]) -> Self {
        let mut views = Vec::with_capacity(N);

        for node in nodes {
            match node.downcast_node::<ChildrenNode>() {
                Some(given) => views.extend_from_slice(&given.children.0),
                None => views.push(node),
            }
        }

        Self(views)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, View> {
        self.0.iter()
    }

    pub fn into_vec(self) -> Vec<View> {
        self.0
    }
}

impl From<Vec<View>> for Children {
    fn from(views: Vec<View>) -> Self {
        Self(views)
    }
}

impl<V: IntoView> FromIterator<V> for Children {
    fn from_iter<I: IntoIterator<Item = V>>(views: I) -> Self {
        Self(views.into_iter().map(IntoView::into_view).collect())
    }
}

impl IntoIterator for Children {
    type Item = View;
    type IntoIter = std::vec::IntoIter<View>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a Children {
    type Item = &'a View;
    type IntoIter = std::slice::Iter<'a, View>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Equal where the views show the same (`View::same_as`), so that a row of a list whose children did not
/// change is kept.
impl PartialEq for Children {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .zip(other)
                .all(|(one, other)| one.same_as(other))
    }
}

impl IntoView for Children {
    fn into_view(self) -> View {
        let whole = match self.0.as_slice() {
            [] => View::empty(),
            [only] => only.clone(),
            views => container(VStackLayout::default(), views.to_vec()),
        };

        View::new(ChildrenNode {
            children: self,
            whole,
        })
    }
}

impl BasicView for Children {}

/// The view that children are: `whole` where it is shown as it is, and `children` for a block it is
/// written in.
struct ChildrenNode {
    children: Children,
    whole: View,
}

impl ViewNode for ChildrenNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        self.whole.lower(context)
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<Self>())
            .is_some_and(|other| self.children == other.children)
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> bool {
        matches!(
            self.update_outcome(old, id, depth, context),
            UpdateOutcome::Updated
        )
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> UpdateOutcome {
        match old.as_any().and_then(|old| old.downcast_ref::<Self>()) {
            Some(old) => self.whole.update_outcome(&old.whole, id, depth, context),
            None => UpdateOutcome::Failed,
        }
    }
}
