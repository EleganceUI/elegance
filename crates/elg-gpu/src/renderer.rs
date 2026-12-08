//! Drawing a scene into a target.

use crate::{GpuContext, LazyQuadPipeline, Target, build_quads, clear_color};
use elg_display::Scene;

/// What a call to [`Renderer::render`] could not draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RenderReport {
    /// Commands the renderer does not draw yet.
    pub unsupported: usize,
}

/// Draws scenes. Pipelines are created when a frame first needs them.
#[derive(Default)]
pub struct Renderer {
    quads: LazyQuadPipeline,
}

impl Renderer {
    /// A renderer with no pipelines yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the quad pipeline exists yet.
    pub fn has_quad_pipeline(&self) -> bool {
        self.quads.is_created()
    }

    /// Draws all of `scene` into `target`, clearing it to the scene's background first.
    pub fn render(&self, context: &GpuContext, scene: &Scene, target: &Target) -> RenderReport {
        let batch = build_quads(scene);
        self.quads.get(context).draw(
            context,
            &target.view,
            (target.width, target.height),
            Some(clear_color(scene.background)),
            &batch.instances,
            &batch.stops,
        );
        RenderReport {
            unsupported: batch.unsupported,
        }
    }
}
