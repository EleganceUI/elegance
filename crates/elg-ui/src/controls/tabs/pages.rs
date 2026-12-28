//! The content of a tab view: that of the selected tab, mounted while the tab is selected.

use super::TabValue;
use super::bar::{Bar, BarTab};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::tree::{ElementId, ElementKind};
use crate::view::update::UpdateOutcome;
use crate::view::{LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{Scope, effect, on_scope_end, untrack};
use std::cell::RefCell;
use std::rc::Rc;

/// Shows the content of the selected tab of `bar`.
pub(super) fn pages_view(bar: &Rc<Bar>) -> View {
    View::new(PagesNode { bar: bar.clone() })
}

/// The content that is mounted. The scope is ended before the element is removed.
struct Shown {
    tab: u64,
    value: TabValue,
    revision: u64,
    view: View,
    scope: Scope,
    element: ElementId,
}

struct PagesNode {
    bar: Rc<Bar>,
}

impl ViewNode for PagesNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(PagesElement);
        let shown: Rc<RefCell<Option<Shown>>> = Rc::default();
        let ending = shown.clone();

        on_scope_end(move || drop(ending.take()));

        let (bar, context) = (self.bar.clone(), context.clone());

        effect(move || {
            let tab = bar.chosen_tab();

            untrack(|| {
                let before = shown.take();
                let next = show(before, tab.as_deref(), id, &context);

                *shown.borrow_mut() = next;
            });
        });

        id
    }
}

/// Shows the content of `tab` inside `host`, where `before` is shown: updated in place where it is of the same value,
/// also when another tab stands for the value now.
fn show(
    before: Option<Shown>,
    tab: Option<&BarTab>,
    host: ElementId,
    context: &LowerContext,
) -> Option<Shown> {
    let page = tab.and_then(|tab| {
        let page = tab.page.borrow().clone()?;

        Some((tab.id, tab.value.borrow().clone(), page))
    });
    let Some((tab, value, page)) = page else {
        if let Some(before) = before {
            hide(before, host, context);
        }

        return None;
    };

    if let Some(mut before) = before {
        if before.value != value {
            hide(before, host, context);
        } else {
            let same = before.tab == tab && before.revision == page.revision;

            (before.tab, before.revision) = (tab, page.revision);

            if same || update(&mut before, &page.view, host, context) {
                return Some(before);
            }

            hide(before, host, context);
        }
    }

    let scope = Scope::new();
    let element = scope.run(|| page.view.lower(context));

    context.tree().attach(host, element);
    context.tree().invalidate_layout(host);

    Some(Shown {
        tab,
        value,
        revision: page.revision,
        view: page.view,
        scope,
        element,
    })
}

/// Makes what is shown show `view`. False where it has to be made again.
fn update(shown: &mut Shown, view: &View, host: ElementId, context: &LowerContext) -> bool {
    let outcome = shown
        .scope
        .run(|| view.update_outcome(&shown.view, shown.element, 0, context));

    match outcome {
        UpdateOutcome::Updated => {}
        UpdateOutcome::Replaced(made) => {
            context
                .tree()
                .replace_child_and_keep_scope(host, shown.element, made);
            shown.element = made;
        }
        UpdateOutcome::Failed => return false,
    }

    shown.view = view.clone();

    true
}

fn hide(shown: Shown, host: ElementId, context: &LowerContext) {
    drop(shown.scope);
    context.tree().remove(shown.element);
    context.tree().invalidate_layout(host);
}

struct PagesElement;

impl PagesElement {
    fn page(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for PagesElement {
    fn name(&self) -> &'static str {
        "TabContent"
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        Self::page(layout, id)
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::page(layout, id).map_or(Size::default(), |page| {
            layout.size_that_fits(page, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(page) = Self::page(layout, id) {
            layout.place(page, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(page) = Self::page(layout, id) {
            layout.paint(page, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        Self::page(layout, id).is_some_and(|page| layout.hit_test(page, point, path))
    }
}
