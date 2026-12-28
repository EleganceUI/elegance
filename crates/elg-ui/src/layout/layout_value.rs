//! Values that a view says to the layout it is a child of: a rank, an order, a column, whatever a
//! layout of your own reads of its children.

use crate::layout::Layout;
use crate::layout::modifiers::LayoutChild;
use crate::tree::ElementId;
use crate::view::{LowerContext, View, ViewNode};
use std::any::{Any, TypeId};
use std::rc::Rc;

/// A kind of value that views say to their layout. Keys are told apart by their `NAME` and the type
/// of their value, and not by their own type, so that two crates that each define it agree.
pub trait LayoutKey: 'static {
    type Value: Clone + 'static;

    /// The name of the key, such as `"app.rank"`.
    const NAME: &'static str;

    /// What a child that said nothing has.
    fn default_value() -> Self::Value;
}

impl LayoutChild {
    /// What the child said for `K`, or its default.
    pub fn value<K: LayoutKey>(&self, layout: &Layout<'_>) -> K::Value {
        layout
            .layout_value::<K::Value>(self.element(), K::NAME)
            .unwrap_or_else(K::default_value)
    }
}

struct LayoutValueSlot;

pub(crate) struct LayoutValueNode {
    pub(crate) content: View,
    pub(crate) name: &'static str,
    pub(crate) kind: TypeId,
    pub(crate) value: Rc<dyn Any>,
}

impl ViewNode for LayoutValueNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = self.content.lower(context);

        context
            .tree()
            .set_layout_value(id, self.name, (self.kind, self.value.clone()));
        context.tree().add_component(id, Rc::new(LayoutValueSlot));

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> crate::view::update::UpdateOutcome {
        use crate::view::update::UpdateOutcome;

        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<LayoutValueNode>())
        else {
            return UpdateOutcome::Failed;
        };

        let Some(slot) = context
            .tree()
            .component(id, depth)
            .and_then(|slot| slot.downcast::<LayoutValueSlot>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        match self
            .content
            .update_outcome(&old.content, id, depth + 1, context)
        {
            UpdateOutcome::Updated => {
                if old.name != self.name || old.kind != self.kind {
                    context.tree().remove_layout_value(id, old.name, old.kind);
                }
                context
                    .tree()
                    .set_layout_value(id, self.name, (self.kind, self.value.clone()));
                context.tree().invalidate_layout(id);

                UpdateOutcome::Updated
            }
            UpdateOutcome::Replaced(made) => {
                context
                    .tree()
                    .set_layout_value(made, self.name, (self.kind, self.value.clone()));
                context.tree().add_component(made, slot);
                context.tree().invalidate_layout(made);

                UpdateOutcome::Replaced(made)
            }
            UpdateOutcome::Failed => UpdateOutcome::Failed,
        }
    }
}
