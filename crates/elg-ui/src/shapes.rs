//! Shapes, which fill what they are offered.

use crate::layout::Layout;
use crate::tree::{ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{ProposedSize, Size};

/// What a shape reports when nothing is proposed.
const DEFAULT_IDEAL_SIZE: Size = Size::new(10.0, 10.0);

struct ShapeElement;

impl ElementKind for ShapeElement {
    fn name(&self) -> &'static str {
        "Shape"
    }

    /// Exactly what is proposed, and the ideal size where nothing is: no other minimum or maximum
    /// than what is asked.
    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        proposal.replacing_unspecified(DEFAULT_IDEAL_SIZE)
    }
}

/// A rectangle that fills its frame. It draws nothing yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rectangle;

impl ViewNode for Rectangle {
    fn lower(&self, context: &LowerContext) -> ElementId {
        context.tree().insert(ShapeElement)
    }
}

impl IntoView for Rectangle {
    fn into_view(self) -> View {
        View::new(self)
    }
}
