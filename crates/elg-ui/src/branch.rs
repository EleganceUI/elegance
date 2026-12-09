//! A view that is one of two, by a condition: switching ends the views of the one that was, with
//! what they made, and makes the other.

use crate::layout::Layout;
use crate::paint::DisplayList;
use crate::prop::{IntoProp, Prop};
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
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
}

impl ViewNode for If {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let holder = context.tree().insert(BranchElement);
        let shown: Rc<RefCell<Shown>> = Rc::default();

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
    let (old_scope, old_element) = {
        let mut shown = shown.borrow_mut();

        (shown.scope.take(), shown.element.take())
    };

    drop(old_scope);

    if let Some(old) = old_element {
        tree.remove(old);
    }

    let scope = Scope::new();
    let element = scope.run(|| view.lower(context));

    tree.attach(holder, element);
    tree.invalidate_layout(holder);

    let mut shown = shown.borrow_mut();

    shown.scope = Some(scope);
    shown.element = Some(element);
}

/// Where the branch that is shown is: it takes the place of it, and lays out as it does.
struct BranchElement;

impl BranchElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).last().copied()
    }
}

impl ElementKind for BranchElement {
    fn name(&self) -> &'static str {
        "If"
    }

    fn flattened_by_layouts(&self) -> bool {
        true
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::content(layout, id).map_or(Size::default(), |content| {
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
        if let Some(content) = Self::content(layout, id) {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| layout.layout_priority(content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| layout.z_index(content))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::content(layout, id).is_some_and(|content| layout.is_spacer(content))
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(content) = Self::content(layout, id) {
            layout.paint(content, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        Self::content(layout, id).is_some_and(|content| layout.hit_test(content, point, path))
    }
}
