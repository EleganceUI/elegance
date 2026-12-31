//! What a stack draws between its children: any view, which is made once and drawn in each gap.

use crate::controls::separator::SeparatorAxisKey;
use crate::graphics::paint::{DisplayList, translate};
use crate::layout::Layout;
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::update::watch_owned_children;
use crate::view::{LowerContext, View, ViewNode};
use elg_geometry::{Axis, HorizontalAlignment, Point, ProposedSize, Rect, Size, VerticalAlignment};
use std::any::Any;

/// Holds the view that is drawn between the children of a stack. It is only drawn: it takes no presses and no focus, and a
/// screen reader passes it.
struct SeparatorElement;

impl ElementKind for SeparatorElement {
    fn name(&self) -> &'static str {
        "Separators"
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        match layout.children(id).first() {
            Some(&child) => layout.size_that_fits(child, proposal),
            None => Size::default(),
        }
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(&child) = layout.children(id).first() {
            layout.place(child, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        for child in layout.paint_order(id) {
            layout.paint(child, list);
        }
    }

    fn allows_hit_testing(&self) -> bool {
        false
    }

    fn active_children(&self, _: &[ElementId]) -> Vec<ElementId> {
        Vec::new()
    }
}

/// What the separators of a stack along `axis` are lowered in.
fn inside(axis: Axis, context: &LowerContext) -> LowerContext {
    let mut environment = context.environment().clone();

    environment.set::<SeparatorAxisKey>(match axis {
        Axis::Horizontal => Axis::Vertical,
        Axis::Vertical => Axis::Horizontal,
    });

    context
        .with_environment(environment)
        .with_rows(None)
        .with_spacer_axis(None)
}

/// Makes the element of `separator` in `parent`, a stack along `axis`.
pub(crate) fn lower_separator(
    separator: &View,
    axis: Axis,
    parent: ElementId,
    context: &LowerContext,
) -> ElementId {
    let context = inside(axis, context);
    let id = context.tree().insert(SeparatorElement);
    let child = separator.lower_owned(&context);

    watch_owned_children(&context, id);
    context.tree().attach(id, child);
    context.tree().attach(parent, id);

    id
}

/// Makes the element `id` of `old`, in a stack along `axis`, show `separator`.
pub(crate) fn update_separator(
    (separator, old): (&View, &View),
    axis: Axis,
    id: ElementId,
    context: &LowerContext,
) {
    let context = inside(axis, context);

    if let Some(&child) = context.tree().children(id).first() {
        separator.update_child(old, id, child, &context);
    }
}

/// Places the element of the separators in a stack along `axis` that has `bounds`: as wide as it wants to be in the room
/// across the stack, of which `fraction` is before it.
pub(crate) fn place_separator(
    layout: &mut Layout<'_>,
    separator: ElementId,
    axis: Axis,
    bounds: Rect,
    fraction: f32,
) {
    let proposal = match axis {
        Axis::Vertical => ProposedSize {
            width: Some(bounds.width),
            height: None,
        },
        Axis::Horizontal => ProposedSize {
            width: None,
            height: Some(bounds.height),
        },
    };
    let size = layout.size_that_fits(separator, proposal);
    let at = match axis {
        Axis::Vertical => Point::new(bounds.x + (bounds.width - size.width) * fraction, bounds.y),
        Axis::Horizontal => Point::new(
            bounds.x,
            bounds.y + (bounds.height - size.height) * fraction,
        ),
    };

    layout.place(separator, at, proposal);
}

/// Draws the separators with their middles at `middles` along `axis`.
pub(crate) fn paint_separators(
    layout: &mut Layout<'_>,
    separator: ElementId,
    axis: Axis,
    middles: &[f32],
    list: &mut DisplayList,
) {
    if middles.is_empty() {
        return;
    }

    let mut drawn = DisplayList::new(list.scale);

    layout.paint(separator, &mut drawn);
    drawn.draw_rings();
    list.absorb(&drawn);

    let frame = layout.frame_of(separator);

    for middle in middles {
        let mut commands = drawn.commands.clone();

        match axis {
            Axis::Vertical => translate(&mut commands, 0.0, middle - frame.center().y),
            Axis::Horizontal => translate(&mut commands, middle - frame.center().x, 0.0),
        }

        list.commands.extend(commands);
    }
}

/// How the children of a stack are aligned across it, which the separators are as well.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Across {
    Horizontal(HorizontalAlignment),
    Vertical(VerticalAlignment),
}

impl Across {
    /// The axis of the stack.
    fn axis(self) -> Axis {
        match self {
            Across::Horizontal(_) => Axis::Vertical,
            Across::Vertical(_) => Axis::Horizontal,
        }
    }

    fn fraction(self, layout: &Layout<'_>) -> f32 {
        match self {
            Across::Horizontal(alignment) => alignment.fraction_in(layout.layout_direction()),
            Across::Vertical(alignment) => super::vertical_fraction(alignment),
        }
    }
}

/// A stack with a view between its children.
pub(crate) struct Separated {
    pub(crate) stack: View,
    pub(crate) separator: View,
    pub(crate) across: Across,
}

/// Its children are the element of the stack and that of the separators.
struct SeparatedElement {
    across: Across,
}

impl SeparatedElement {
    /// The middles of the spaces between the children that are not flexible space themselves.
    fn middles(&self, layout: &mut Layout<'_>, stack: ElementId) -> Vec<f32> {
        let mut frames = Vec::new();

        for child in layout.layout_children(stack) {
            if !layout.is_spacer(child) {
                frames.push(layout.frame_of(child));
            }
        }

        frames
            .windows(2)
            .map(|pair| {
                let (one, other) = (pair[0], pair[1]);

                // From right to left as well.
                match self.across.axis() {
                    Axis::Vertical => (one.max_y().min(other.max_y()) + one.y.max(other.y)) / 2.0,
                    Axis::Horizontal => (one.max_x().min(other.max_x()) + one.x.max(other.x)) / 2.0,
                }
            })
            .collect()
    }
}

impl ElementKind for SeparatedElement {
    fn name(&self) -> &'static str {
        "SeparatedStack"
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    fn is_about_the_first(&self) -> bool {
        true
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        match layout.children(id).first() {
            Some(&stack) => layout.size_that_fits(stack, proposal),
            None => Size::default(),
        }
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        let &[stack, separator] = &layout.children(id)[..] else {
            return;
        };
        let fraction = self.across.fraction(layout);

        layout.place(stack, Point::new(bounds.x, bounds.y), proposal);
        place_separator(layout, separator, self.across.axis(), bounds, fraction);
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let &[stack, separator] = &layout.children(id)[..] else {
            return;
        };

        list.raised = None;
        layout.paint(stack, list);

        let raised = list.raised.take();
        let end = list.commands.len();
        let middles = self.middles(layout, stack);

        paint_separators(layout, separator, self.across.axis(), &middles, list);

        // Behind the children that are in front of the others, as one that is pinned.
        if let Some(raised) = raised {
            let count = list.commands.len() - end;

            list.commands[raised..].rotate_right(count);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        match layout.children(id).first() {
            Some(&stack) => layout.hit_test(stack, point, path),
            None => false,
        }
    }
}

impl ViewNode for Separated {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<Self>())
            .is_some_and(|other| {
                self.across == other.across
                    && self.stack.same_as(&other.stack)
                    && self.separator.same_as(&other.separator)
            })
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(SeparatedElement {
            across: self.across,
        });
        let stack = self.stack.lower_owned(context);

        watch_owned_children(context, id);
        context.tree().attach(id, stack);
        lower_separator(&self.separator, self.across.axis(), id, context);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Self>()) else {
            return false;
        };
        let &[stack, separator] = &context.tree().children(id)[..] else {
            return false;
        };

        if self.across.axis() != old.across.axis() {
            return false;
        }

        if self.across != old.across {
            let across = self.across;

            context
                .tree()
                .update_kind::<SeparatedElement>(id, |element| {
                    element.across = across;

                    Change::Layout
                });
        }

        self.stack.update_child(&old.stack, id, stack, context);
        update_separator(
            (&self.separator, &old.separator),
            self.across.axis(),
            separator,
            context,
        );

        true
    }
}
