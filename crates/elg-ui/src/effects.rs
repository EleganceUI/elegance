//! Effects: how a view's content is hit, clipped and moved, without changing its layout.

use crate::layout::Layout;
use crate::prop::{IntoProp, Prop};
use crate::shapes::{AreaCache, IntoShape, Shape, ShapeKind};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};

/// What one effect modifier asks for. Each modifier is an element of its own, so chained ones
/// apply one after the other.
#[derive(Default)]
struct Effects {
    clip_shape: Option<Shape>,
    content_shape: Option<Shape>,
    /// False: the view and everything in it ignore the pointer.
    ignores_hits: bool,
    offset: Option<(Prop<f32>, Prop<f32>)>,
    z_index: Option<Prop<f32>>,
}

struct EffectElement {
    clip_shape: Option<ShapeKind>,
    content_shape: Option<ShapeKind>,
    allows_hit_testing: bool,
    offset: Point,
    z_index: Option<f32>,
    clip_area: AreaCache,
    content_area: AreaCache,
}

impl EffectElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for EffectElement {
    fn name(&self) -> &'static str {
        "Effect"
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

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::content(layout, id).is_some_and(|content| layout.is_spacer(content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        match self.z_index {
            Some(z) => z,
            None => Self::content(layout, id).map_or(0.0, |content| layout.z_index(content)),
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        if !self.allows_hit_testing {
            return false;
        }

        // The content is drawn offset, so it is hit there. The shapes are tested at the frame, and
        // the point is moved instead.
        let point = Point::new(point.x - self.offset.x, point.y - self.offset.y);
        let frame = layout.frame_of(id);
        let content = Self::content(layout, id);

        if let Some(shape) = &self.content_shape {
            if !shape.contains(point, frame, &mut self.content_area) {
                return false;
            }

            // What is under the pointer is noted, if there is something; the shape takes the hit
            // either way.
            if let Some(content) = content {
                layout.hit_test(content, point, path);
            }

            return true;
        }

        if let Some(shape) = &self.clip_shape
            && !shape.contains(point, frame, &mut self.clip_area)
        {
            return false;
        }

        content.is_some_and(|content| layout.hit_test(content, point, path))
    }
}

struct Effected {
    content: View,
    effects: Effects,
}

impl ViewNode for Effected {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let effects = &self.effects;
        let id = context.tree().insert(EffectElement {
            clip_shape: effects.clip_shape.as_ref().map(|s| s.kind().clone()),
            content_shape: effects.content_shape.as_ref().map(|s| s.kind().clone()),
            allows_hit_testing: !effects.ignores_hits,
            offset: Point::default(),
            z_index: None,
            clip_area: AreaCache::default(),
            content_area: AreaCache::default(),
        });

        if let Some((x, y)) = &effects.offset {
            context.bind(id, x.clone(), |effect: &mut EffectElement, x| {
                effect.offset.x = x;

                Change::None
            });
            context.bind(id, y.clone(), |effect: &mut EffectElement, y| {
                effect.offset.y = y;

                Change::None
            });
        }

        if let Some(z) = &effects.z_index {
            context.bind(id, z.clone(), |effect: &mut EffectElement, z| {
                effect.z_index = Some(z);

                Change::None
            });
        }

        let content = self.content.lower(context);

        context.tree().attach(id, content);

        id
    }
}

fn effected(content: impl IntoView, effects: Effects) -> View {
    View::new(Effected {
        content: content.into_view(),
        effects,
    })
}

/// The modifiers that change how a view is hit and moved.
pub trait EffectsExt: IntoView + Sized {
    /// Draws and takes hits only inside `shape`, which fills the view's bounds.
    fn clip_shape(self, shape: impl IntoShape) -> View {
        effected(
            self,
            Effects {
                clip_shape: Some(shape.into_shape()),
                ..Effects::default()
            },
        )
    }

    /// Clips to the bounds.
    fn clipped(self) -> View {
        self.clip_shape(crate::shapes::Rectangle)
    }

    /// Clips to a rounded rectangle.
    fn corner_radius(self, radius: f32) -> View {
        self.clip_shape(Shape::rounded_rectangle(radius))
    }

    /// Takes hits where `shape`, which fills the view's bounds, is instead of where the content
    /// draws.
    fn content_shape(self, shape: impl IntoShape) -> View {
        effected(
            self,
            Effects {
                content_shape: Some(shape.into_shape()),
                ..Effects::default()
            },
        )
    }

    /// With false, the view and everything in it ignore the pointer.
    fn allows_hit_testing(self, allows: bool) -> View {
        effected(
            self,
            Effects {
                ignores_hits: !allows,
                ..Effects::default()
            },
        )
    }

    /// Moves what is drawn, and where it is hit, without moving the layout.
    fn offset(self, x: impl IntoProp<f32>, y: impl IntoProp<f32>) -> View {
        effected(
            self,
            Effects {
                offset: Some((x.into_prop(), y.into_prop())),
                ..Effects::default()
            },
        )
    }

    /// Where the view is among its siblings: higher is in front.
    fn z_index(self, z: impl IntoProp<f32>) -> View {
        effected(
            self,
            Effects {
                z_index: Some(z.into_prop()),
                ..Effects::default()
            },
        )
    }
}

impl<V: IntoView> EffectsExt for V {}
