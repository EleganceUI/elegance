//! Drawing a scene into a target.

use crate::quad::{Draw, Run};
use crate::{
    Effects, GpuContext, LazyQuadPipeline, MASK_SAMPLES, MaskKey, MipPipeline, PathMasks,
    QuadBatch, Source, Target, TextureCache, build_quads, clear_color,
};
use elg_display::Scene;
use std::sync::OnceLock;

/// What a call to [`Renderer::render`] could not draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RenderReport {
    /// Commands the renderer does not draw yet.
    pub unsupported: usize,
}

/// Which texture a stretch of instances samples.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RunKey {
    Image(u64),
    Mask(MaskKey),
}

/// Draws scenes. Pipelines are created when a frame first needs them.
#[derive(Default)]
pub struct Renderer {
    quads: LazyQuadPipeline,
    mips: OnceLock<MipPipeline>,
    textures: TextureCache,
    masks: PathMasks,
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

    /// The path masks that have been drawn.
    pub fn masks(&self) -> &PathMasks {
        &self.masks
    }

    /// Groups consecutive instances that sample the same texture, making textures as needed.
    fn runs(&mut self, context: &GpuContext, batch: &QuadBatch) -> Vec<Run> {
        let pipeline = self.quads.get(context);
        let mips = self
            .mips
            .get_or_init(|| MipPipeline::new(context, &pipeline.image_layout));
        // Fewer effects draw paths without multisampling.
        let samples = if context.effects() == Effects::Full {
            MASK_SAMPLES
        } else {
            1
        };
        let mut runs: Vec<Run> = Vec::new();
        let mut current: Option<RunKey> = None;
        for (index, source) in batch.sources.iter().enumerate() {
            let key = source.as_ref().map(|s| match s {
                Source::Image(image) => RunKey::Image(image.id()),
                Source::Mask(mask) => RunKey::Mask(mask.key(samples)),
            });
            let index = index as u32;
            if let Some(run) = runs.last_mut()
                && key == current
            {
                run.instances.end = index + 1;
                continue;
            }
            let group = match source {
                Some(Source::Image(image)) => self.textures.bind_group(
                    context,
                    image,
                    &pipeline.image_layout,
                    &pipeline.sampler,
                    mips,
                ),
                Some(Source::Mask(mask)) => self.masks.bind_group(
                    context,
                    mask,
                    samples,
                    &pipeline.image_layout,
                    &pipeline.sampler,
                ),
                None => None,
            };
            // A texture that cannot be made leaves the blank one bound, which is transparent, so
            // its instances draw nothing.
            runs.push(Run {
                instances: index..index + 1,
                image: group,
            });
            current = key;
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
