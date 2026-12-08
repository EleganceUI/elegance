//! Decoration: a second view drawn behind, in front of, or as a mask of a view, without changing
//! its layout.

use crate::layout::{Layout, aligned_position};
use crate::prop::IntoProp;
use crate::shapes::{IntoShape, Shape};
use crate::tree::{ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Alignment, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};

/// Where the second view goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// Behind the content: hits go to the content first.
    Behind,
    /// In front of the content: hits go to the decoration first.
    InFront,
    /// Not drawn itself: it limits the content to where it is, and takes no hits of its own.
    Mask,
}

struct DecorationElement {
    placement: Placement,
    alignment: Alignment,
}

impl DecorationElement {
    /// The content, which is the first child, and the decoration, which is the second.
    fn parts(layout: &Layout<'_>, id: ElementId) -> Option<(ElementId, ElementId)> {
        match layout.children(id).as_slice() {
            [content, decoration, ..] => Some((*content, *decoration)),
            _ => None,
        }
    }
}

impl ElementKind for DecorationElement {
    fn name(&self) -> &'static str {
        "Decoration"
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::parts(layout, id).map_or(Size::default(), |(content, _)| {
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
        let Some((content, decoration)) = Self::parts(layout, id) else {
            return;
        };

        layout.place(content, Point::new(bounds.x, bounds.y), proposal);

        // The decoration is offered exactly the content's size and aligned within it.
        let offer = ProposedSize {
            width: Some(bounds.width),
            height: Some(bounds.height),
        };
        let size = layout.size_that_fits(decoration, offer);

        layout.place(
            decoration,
            aligned_position(bounds, size, self.alignment),
            offer,
        );
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::parts(layout, id).map_or(0.0, |(content, _)| layout.layout_priority(content))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::parts(layout, id).is_some_and(|(content, _)| layout.is_spacer(content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::parts(layout, id).map_or(0.0, |(content, _)| layout.z_index(content))
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let Some((content, decoration)) = Self::parts(layout, id) else {
            return false;
        };

        match self.placement {
            Placement::InFront => {
                layout.hit_test(decoration, point, path) || layout.hit_test(content, point, path)
            }
            Placement::Mask => {
                // What the mask hits is not kept: it takes no hits, and limits the content's.
                let mut mask_path = Vec::new();

                layout.hit_test(decoration, point, &mut mask_path)
                    && layout.hit_test(content, point, path)
            }
            Placement::Behind => {
                layout.hit_test(content, point, path) || layout.hit_test(decoration, point, path)
            }
        }
    }
}

struct Decorated {
    content: View,
    decoration: View,
    placement: Placement,
    alignment: Alignment,
}

impl ViewNode for Decorated {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(DecorationElement {
            placement: self.placement,
            alignment: self.alignment,
        });
        let content = self.content.lower(context);

        context.tree().attach(id, content);

        // A spacer in the decoration is not a spacer of the stack the view is in.
        let decoration = self.decoration.lower(&context.with_spacer_axis(None));

        context.tree().attach(id, decoration);

        id
    }
}

fn decorated(
    content: impl IntoView,
    decoration: impl IntoView,
    placement: Placement,
    alignment: Alignment,
) -> View {
    View::new(Decorated {
        content: content.into_view(),
        decoration: decoration.into_view(),
        placement,
        alignment,
    })
}

/// The modifiers that add a second view.
pub trait DecorationExt: IntoView + Sized {
    /// A view behind this one, sized to it and centred.
    fn background_view(self, view: impl IntoView) -> View {
        self.background_aligned(view, Alignment::CENTER)
    }

    /// A view behind this one, sized to it and aligned.
    fn background_aligned(self, view: impl IntoView, alignment: Alignment) -> View {
        decorated(self, view, Placement::Behind, alignment)
    }

    /// A fill behind this view.
    fn background(self, style: impl IntoProp<ShapeStyle>) -> View {
        self.background_view(Shape::rectangle().fill(style))
    }

    /// A fill in the shape behind this view.
    fn background_in(self, style: impl IntoProp<ShapeStyle>, shape: impl IntoShape) -> View {
        self.background_view(shape.into_shape().fill(style))
    }

    /// A view in front of this one, sized to it and centred.
    fn overlay(self, view: impl IntoView) -> View {
        self.overlay_aligned(view, Alignment::CENTER)
    }

    /// A view in front of this one, sized to it and aligned.
    fn overlay_aligned(self, view: impl IntoView, alignment: Alignment) -> View {
        decorated(self, view, Placement::InFront, alignment)
    }

    /// A line of `width` points inside the edge of this view.
    fn border(self, color: impl IntoProp<Color>, width: f32) -> View {
        self.border_in(color, width, Shape::rectangle())
    }

    /// A line of `width` points inside the edge of `shape` over this view.
    fn border_in(self, color: impl IntoProp<Color>, width: f32, shape: impl IntoShape) -> View {
        self.overlay(shape.into_shape().stroke_border(color, width))
    }

    /// Shows this view only where `mask`, sized to it and centred, is opaque.
    fn mask(self, mask: impl IntoView) -> View {
        self.mask_aligned(mask, Alignment::CENTER)
    }

    /// Shows this view only where `mask`, sized to it and aligned, is opaque.
    fn mask_aligned(self, mask: impl IntoView, alignment: Alignment) -> View {
        decorated(self, mask, Placement::Mask, alignment)
    }
}

impl<V: IntoView> DecorationExt for V {}
