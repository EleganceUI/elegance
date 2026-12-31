//! What a view says to the one it is in.

use crate::ext::ModifierFn;
use crate::graphics::effects::{Effects, effect};
use crate::layout::layout_value::{LayoutKey, LayoutValueNode};
use crate::layout::modifiers::{LayoutPriorityModifier, layout_modified};
use crate::scroll::ScrollTargetView;
use crate::split::{PaneSize, PaneSizeModifier, PaneSizeOptions, PaneVisibleModifier};
use crate::stacks::grid_view::{GridCell, grid_cell};
use crate::view::identity::IdNode;
use crate::view::lifecycle::ObservedValue;
use crate::view::transition::TransitionNode;
use crate::{IntoBinding, IntoProp, Number, View};
use elg_animation::{Pose, Transition};
use elg_geometry::{Alignment, HorizontalAlignment};
use std::any::TypeId;
use std::rc::Rc;

/// What a view says to the one it is in: its cell in a grid, its size in a split view, how important it is to a
/// layout, which view it is, and how it comes and goes.
///
/// Every view and every component has it, with nothing to derive: only the view around can use what it says.
/// On a component it stays around the modifiers of its families, in whatever order they are written:
/// `Card().grid_cell_columns(2).padding(8)` spans two columns, padding and all.
///
/// The methods of the component itself come before it, since what it gives is another type. The single modifiers of
/// `#[ext(only(padding))]` are such methods: `Avatar().padding(8).grid_cell_columns(2)`.
#[crate::dot_helpers]
pub trait Placement<Out = Self>: Sized {
    /// Takes one modifier. The others are made of it.
    fn place(self, modifier: impl ModifierFn) -> Out;

    // In a grid.

    /// Makes the view a cell of that many columns of a [`Grid`](crate::Grid), at least one.
    fn grid_cell_columns(self, count: usize) -> Out {
        self.place(grid_cell(GridCell {
            columns: Some(count.max(1)),
            ..GridCell::default()
        }))
    }

    /// Where the view sits in its cell, instead of what the column, the row and the grid say.
    fn grid_cell_alignment(self, alignment: impl Into<Alignment>) -> Out {
        self.place(grid_cell(GridCell {
            alignment: Some(alignment.into()),
            ..GridCell::default()
        }))
    }

    /// Where the views of the column of this one sit in it, unless a view says otherwise. The first
    /// view of a column that says it is the one that counts.
    fn grid_column_alignment(self, alignment: impl Into<HorizontalAlignment>) -> Out {
        self.place(grid_cell(GridCell {
            column_alignment: Some(alignment.into()),
            ..GridCell::default()
        }))
    }

    // In a split view.

    /// The size of the view as a pane of an [`HSplitView`](crate::HSplitView) (its width) or a [`VSplitView`](crate::VSplitView) (its height), in points.
    /// None is its ideal size. Dragging a divider writes the sizes of the panes on both sides of it, so an app can
    /// save them and give them back, and setting it moves the dividers.
    ///
    /// It is the size that the pane has when there is room for it: it is held to what the pane can be, and what the
    /// window gains or loses goes to a pane as [`HSplitView`](crate::HSplitView) says, without being written. A pane that is hidden by
    /// an `If` and shown again has the size that it had.
    fn pane_size(self, size: impl IntoBinding<Option<f32>>) -> Out {
        self.pane_size_with(size, |options| options)
    }

    /// The same, with limits: `.pane_size(size, min: 180, max: 400)` in `elg!`. A divider stops at them, whatever the
    /// content can be. Without one, the content says it: a pane is no smaller than its content can be, and no larger than
    /// its content gets when it is offered more, so a pane without a largest size grows only if its content fills.
    fn pane_size_with(
        self,
        size: impl IntoBinding<Option<f32>>,
        options: impl FnOnce(PaneSizeOptions) -> PaneSizeOptions,
    ) -> Out {
        self.place(layout_modified(PaneSizeModifier(PaneSize {
            size: size.into_binding(),
            limits: options(PaneSizeOptions::default()),
        })))
    }

    /// Whether the view shows as a pane of an [`HSplitView`](crate::HSplitView) or a [`VSplitView`](crate::VSplitView), making it closable
    /// by dragging a divider beside it well below its least size. Dragging back in the same drag
    /// opens it again, and opening a closed pane restores the size it had before it closed.
    ///
    /// While `visible` is false, the pane is hidden and the other panes take its room; its state is
    /// kept. The divider writes `visible` and follows it. A change inside
    /// `with_animation` slides the pane out behind the one after it, or past the end where it
    /// is the last, and back in.
    fn pane_visible(self, visible: impl IntoBinding<bool>) -> Out {
        self.place(layout_modified(PaneVisibleModifier(visible.into_binding())))
    }

    // In a scroll view.

    /// Marks this view as an explicit snap alignment boundary for enclosing
    /// [`ScrollView`](crate::ScrollView)s configured with [`ScrollSnapBehavior::ViewAligned`](crate::ScrollSnapBehavior::ViewAligned).
    fn scroll_target(self) -> Out {
        self.place(|content| View::new(ScrollTargetView { content }))
    }

    // In any layout.

    /// Says `value` for `K` to the layout this view is a child of, which reads it with
    /// [`LayoutChild::value`](crate::LayoutChild::value). It is said by the view that is the child: a modifier put around it
    /// afterwards hides it.
    fn layout_value<K: LayoutKey>(self, value: K::Value) -> Out {
        let value = Rc::new(value);

        self.place(move |content| {
            View::new(LayoutValueNode {
                content,
                name: K::NAME,
                kind: TypeId::of::<K::Value>(),
                value,
            })
        })
    }

    /// Stacks give views of higher priority room first.
    fn layout_priority(self, priority: impl Number) -> Out {
        let priority = priority.to_f32();
        self.place(layout_modified(LayoutPriorityModifier { priority }))
    }

    /// Where the view is among its siblings: higher is in front.
    fn z_index(self, z: impl IntoProp<f32>) -> Out {
        self.place(effect(Effects {
            z_index: Some(z.into_prop()),
            ..Effects::default()
        }))
    }

    // Which view it is, and how it comes and goes.

    /// Explicitly keys this view by `key`: changing `key` tears down its scope and state, remounts
    /// it fresh, and runs any active enter/exit transitions.
    fn id<V: ObservedValue>(self, key: V) -> Out {
        let key = key.into_observed_prop();

        self.place(move |content| View::new(IdNode { content, key }))
    }

    /// How this view comes in and goes out of a view that changes, inside `with_animation`.
    fn transition(self, transition: impl Into<Transition>) -> Out {
        let transition = transition.into();

        self.place(move |content| {
            View::new(TransitionNode {
                content,
                transition,
            })
        })
    }

    /// The same with a look of your own that the view comes from and goes back to:
    /// `.transition(opacity: 0, rotation: -8, blur: 6)`. See [`Transition::new`].
    fn transition_with(self, away: impl FnOnce(Pose) -> Pose) -> Out {
        self.transition(Transition::new(away))
    }
}
