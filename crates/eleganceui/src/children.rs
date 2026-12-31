//! What takes the views of a block of `elg!`.

use elg_ui::Children;

/// Takes the views of a block: `Name(..) { .. }` in `elg!`.
///
/// `#[component]` implements it for a component with a prop `children: Children`, and
/// `#[derive(ChildrenExt)]` for a struct with such a field. By hand it is one method, which gives back
/// the element that has them:
///
/// ```
/// use eleganceui::prelude::*;
///
/// #[derive(Default)]
/// struct Panel {
///     rows: Vec<View>,
/// }
///
/// impl ChildrenExt for Panel {
///     fn children(mut self, children: Children) -> Self {
///         self.rows = children.into_vec();
///         self
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not take a block of children",
    label = "this has a `{{ .. }}` block",
    note = "a modifier among the arguments, such as `on_appear: ..`, makes a `View`: write it after the block, `Name {{ .. }}.on_appear(..)`",
    note = "a component takes a block with a prop `children: Children`, and a struct with such a field and `#[derive(ChildrenExt)]`"
)]
pub trait ChildrenExt<Out = Self>: Sized {
    fn children(self, children: Children) -> Out;
}
