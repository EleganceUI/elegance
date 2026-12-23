//! A view that is one of two, by a condition: switching ends the views of the one that was, with
//! what they made, and makes the other.

use crate::environment::prop::{IntoProp, Prop};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::{Transition, current_animation};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{Scope, effect, on_scope_end, untrack};
use std::cell::RefCell;
use std::rc::Rc;

/// One of two views, by a condition. Switching removes the views of the branch that was, including
/// the state made inside them, and builds the other. Inside a stack the branch that is shown is a
/// direct child of the stack, and an empty one takes no room.
pub struct If {
    condition: Prop<bool>,
    then: View,
    otherwise: View,
}

#[crate::dot_helpers]
impl If {
    /// `then` while `condition` is true, and nothing while it is not.
    pub fn new(condition: impl IntoProp<bool>, then: impl IntoView) -> Self {
        Self {
            condition: condition.into_prop(),
            then: then.into_view(),
            otherwise: View::empty(),
        }
    }

    /// What is shown while the condition is false.
    pub fn otherwise(mut self, view: impl IntoView) -> Self {
        self.otherwise = view.into_view();

        self
    }
}

impl IntoView for If {
    fn into_view(self) -> View {
        View::new(self)
    }
}

/// What is shown now, and the scope that owns what it made.
#[derive(Default)]
struct Shown {
    branch: Option<bool>,
    scope: Option<Scope>,
    element: Option<ElementId>,
    /// What went and is still on its way out, with what drew it.
    exiting: Rc<RefCell<Vec<ElementId>>>,
}

// TODO(update): update in place (`ViewNode::update`): rebind the condition, and update the branch that is shown where
// it is the same branch. Until then it is made again where its view changes.
impl ViewNode for If {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let shown: Rc<RefCell<Shown>> = Rc::default();
        let holder = context.tree().insert(BranchElement {
            exiting: shown.borrow().exiting.clone(),
        });

        // What finished leaving is removed after a layout, outside it.
        let (leaving, finishing) = (shown.borrow().exiting.clone(), context.tree().downgrade());

        context.tree().register_sync(
            holder,
            Rc::new(move || {
                let Some(tree) = finishing.upgrade() else {
                    return;
                };
                let gone: Vec<ElementId> = leaving
                    .borrow()
                    .iter()
                    .copied()
                    .filter(|id| tree.exit_is_over(*id))
                    .collect();

                leaving.borrow_mut().retain(|id| !gone.contains(id));

                for id in gone {
                    tree.remove(id);
                }

                tree.invalidate_layout(holder);
            }),
        );

        let (condition, then, otherwise) = (
            self.condition.clone(),
            self.then.clone(),
            self.otherwise.clone(),
        );
        let (tree, context) = (context.tree().clone(), context.clone());
        let ending = shown.clone();

        effect({
            let shown = shown.clone();

            move || {
                let on = condition.get(context.environment());

                untrack(|| {
                    if shown.borrow().branch == Some(on) {
                        return;
                    }

                    switch(
                        &tree,
                        &context,
                        holder,
                        &shown,
                        if on { &then } else { &otherwise },
                    );

                    shown.borrow_mut().branch = Some(on);
                });
            }
        });

        // What it made ends with the scope above, effects first.
        on_scope_end(move || {
            let scope = ending.borrow_mut().scope.take();

            drop(scope);
        });

        holder
    }
}

/// Ends the branch that is shown, and shows `view`.
fn switch(
    tree: &TreeRef,
    context: &LowerContext,
    holder: ElementId,
    shown: &Rc<RefCell<Shown>>,
    view: &View,
) {
    // What the old branch made ends before its elements go.
    let (old_scope, old_element, first) = {
        let mut shown = shown.borrow_mut();

        (
            shown.scope.take(),
            shown.element.take(),
            shown.branch.is_none(),
        )
    };

    // The change is animated if what made it was, and the first view is not.
    let animation = current_animation().filter(|_| !first);

    drop(old_scope);

    if let Some(old) = old_element {
        let exiting = shown.borrow().exiting.clone();

        // It stays as it was while it leaves; with nothing to animate it goes at once.
        if tree.transition_out(old, animation.as_deref()) {
            exiting.borrow_mut().push(old);
        } else {
            tree.remove(old);
        }
    }

    let scope = Scope::new();
    let lowered = scope.run(|| view.lower(context));
    let element = tree.with_transition(lowered, Transition::opacity());

    tree.transition_in(element, animation.as_deref());

    tree.attach(holder, element);
    tree.invalidate_layout(holder);

    let mut shown = shown.borrow_mut();

    shown.scope = Some(scope);
    shown.element = Some(element);
}

/// Where the branch that is shown is: it takes the place of it, and lays out as it does.
struct BranchElement {
    exiting: Rc<RefCell<Vec<ElementId>>>,
}

impl BranchElement {
    /// What is shown now: the last of the children that are not leaving.
    fn content(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        let leaving = self.exiting.borrow();

        layout
            .children(id)
            .into_iter()
            .rfind(|child| !leaving.contains(child))
    }
}

impl ElementKind for BranchElement {
    fn name(&self) -> &'static str {
        "If"
    }

    fn flattened_by_layouts(&self) -> bool {
        true
    }

    fn exiting_children(&self) -> Vec<ElementId> {
        self.exiting.borrow().clone()
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        self.content(layout, id).map_or(Size::default(), |content| {
            layout.size_that_fits(content, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = self.content(layout, id) {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn grid_cell(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> crate::stacks::grid_view::GridCell {
        self.content(layout, id)
            .map_or_else(Default::default, |content| layout.grid_cell(content))
    }

    fn pane_size(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> Option<elg_reactive::Binding<Option<f32>>> {
        self.content(layout, id)
            .and_then(|content| layout.pane_size(content))
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        self.content(layout, id)
            .map_or(0.0, |content| layout.layout_priority(content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        self.content(layout, id)
            .map_or(0.0, |content| layout.z_index(content))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        self.content(layout, id)
            .is_some_and(|content| layout.is_spacer(content))
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let leaving = self.exiting.borrow().clone();

        // What is leaving is drawn where it was, behind what came.
        for old in &leaving {
            layout.paint(*old, list);
        }

        if let Some(content) = self.content(layout, id) {
            layout.paint(content, list);
        }

        // What is over is removed by the layout that follows.
        if leaving.iter().any(|old| layout.exit_finished(*old)) {
            layout.request_sync(id);

            list.animating = true;
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        self.content(layout, id)
            .is_some_and(|content| layout.hit_test(content, point, path))
    }
}
