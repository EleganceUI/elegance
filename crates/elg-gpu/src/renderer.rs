//! Drawing a scene into a target.

use crate::quad::{Draw, Run};
use crate::{
    GpuContext, LazyQuadPipeline, MipPipeline, QuadBatch, Target, TextureCache, build_quads,
    clear_color,
};
use elg_display::Scene;
use std::sync::OnceLock;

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
    mips: OnceLock<MipPipeline>,
    textures: TextureCache,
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

    /// The images that have textures on the GPU.
    pub fn textures(&self) -> &TextureCache {
        &self.textures
    }

    /// Groups consecutive instances that sample the same image, uploading images as needed.
    fn runs(&mut self, context: &GpuContext, batch: &QuadBatch) -> Vec<Run> {
        let pipeline = self.quads.get(context);
        let mips = self
            .mips
            .get_or_init(|| MipPipeline::new(context, &pipeline.image_layout));
        let mut runs: Vec<Run> = Vec::new();
        let mut current: Option<u64> = None;
        for (index, image) in batch.images.iter().enumerate() {
            let id = image.as_ref().map(|i| i.id());
            let index = index as u32;
            if let Some(run) = runs.last_mut()
                && id == current
            {
                run.instances.end = index + 1;
                continue;
            }
            let group = image.as_ref().and_then(|i| {
                self.textures.bind_group(
                    context,
                    i,
                    &pipeline.image_layout,
                    &pipeline.sampler,
                    mips,
                )
            });
            // An image that cannot be drawn leaves its instance with the blank texture, which is
            // transparent, so it draws nothing.
            runs.push(Run {
                instances: index..index + 1,
                image: group,
            });
            current = id;
        }
        runs
    }

    /// Draws all of `scene` into `target`, clearing it to the scene's background first.
    pub fn render(&mut self, context: &GpuContext, scene: &Scene, target: &Target) -> RenderReport {
        let batch = build_quads(scene);
        let runs = self.runs(context, &batch);
        self.quads.get(context).draw(
            context,
            &target.view,
            (target.width, target.height),
            Some(clear_color(scene.background)),
            &Draw {
                instances: &batch.instances,
                stops: &batch.stops,
                runs: &runs,
            },
        );
        RenderReport {
            unsupported: batch.unsupported,
        }
    }
}
