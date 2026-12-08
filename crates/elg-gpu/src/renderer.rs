//! Drawing a scene into a target.

use crate::quad::{Draw, Run};
use crate::{
    Blur, Channels, Effects, GpuContext, LazyQuadPipeline, MASK_SAMPLES, MaskKey, MipPipeline,
    PathMasks, QuadBatch, Source, Target, TextureCache, build_plan, clear_color,
};
use elg_display::Scene;
use std::collections::HashMap;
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
    Layer(u32),
    Shadow(u32),
}

/// Draws scenes. Pipelines are created when a frame first needs them.
#[derive(Default)]
pub struct Renderer {
    quads: LazyQuadPipeline,
    mips: OnceLock<MipPipeline>,
    textures: TextureCache,
    masks: PathMasks,
    blur: Blur,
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
    fn runs(
        &mut self,
        context: &GpuContext,
        batch: &QuadBatch,
        layers: &HashMap<u32, wgpu::BindGroup>,
        shadows: &HashMap<u32, wgpu::BindGroup>,
    ) -> Vec<Run> {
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
                Source::Layer(id) => RunKey::Layer(*id),
                Source::LayerShadow(id) => RunKey::Shadow(*id),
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
                Some(Source::Layer(id)) => layers.get(id).cloned(),
                Some(Source::LayerShadow(id)) => shadows.get(id).cloned(),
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
        let plan = build_plan(scene, context.effects());
        let mut layers: HashMap<u32, wgpu::BindGroup> = HashMap::new();
        let mut shadows: HashMap<u32, wgpu::BindGroup> = HashMap::new();
        // Kept until the frame is submitted: the passes that sample them hold only views.
        let mut images = Vec::new();
        let mut blurs = Vec::new();
        let mut unsupported = 0;
        for pass in &plan.passes {
            unsupported += pass.batch.unsupported;
            let runs = self.runs(context, &pass.batch, &layers, &shadows);
            let draw = Draw {
                instances: &pass.batch.instances,
                stops: &pass.batch.stops,
                runs: &runs,
            };
            match pass.layer {
                None => {
                    self.quads.get(context).draw(
                        context,
                        &target.view,
                        (target.width, target.height),
                        Some(clear_color(scene.background)),
                        &draw,
                    );
                }
                Some(id) => {
                    let limit = context.device.limits().max_texture_dimension_2d;
                    if pass.size.0 > limit || pass.size.1 > limit {
                        elg_core::log_error(&format!(
                            "a layer of {}x{} pixels is too large to draw",
                            pass.size.0, pass.size.1
                        ));
                        continue;
                    }
                    let image = Target::offscreen(context, pass.size.0, pass.size.1);
                    self.quads.get(context).draw(
                        context,
                        &image.view,
                        pass.size,
                        Some([0.0; 4]),
                        &draw,
                    );
                    let quad = self.quads.get(context);
                    // A blurred layer is sampled from its blurred image instead.
                    let blurred = pass.blur.map(|b| {
                        self.blur.blur(
                            context,
                            &quad.image_layout,
                            &image.view,
                            pass.size,
                            b.sigma,
                            Channels::Color,
                            b.clamp_edges,
                        )
                    });
                    let sampled = blurred.as_ref().map_or(&image.view, |b| &b.view);
                    let group = context
                        .device
                        .create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("layer"),
                            layout: &quad.image_layout,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: wgpu::BindingResource::TextureView(sampled),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::Sampler(&quad.sampler),
                                },
                            ],
                        });
                    if let Some(blurred) = blurred {
                        blurs.push(blurred);
                    }
                    if let Some(sigma) = pass.shadow_blur {
                        let alpha = self.blur.blur(
                            context,
                            &quad.image_layout,
                            &image.view,
                            pass.size,
                            sigma,
                            Channels::Alpha,
                            false,
                        );
                        let group = context
                            .device
                            .create_bind_group(&wgpu::BindGroupDescriptor {
                                label: Some("layer shadow"),
                                layout: &quad.image_layout,
                                entries: &[
                                    wgpu::BindGroupEntry {
                                        binding: 0,
                                        resource: wgpu::BindingResource::TextureView(&alpha.view),
                                    },
                                    wgpu::BindGroupEntry {
                                        binding: 1,
                                        resource: wgpu::BindingResource::Sampler(&quad.sampler),
                                    },
                                ],
                            });
                        shadows.insert(id, group);
                        blurs.push(alpha);
                    }
                    layers.insert(id, group);
                    images.push(image);
                }
            }
        }
        drop((images, blurs));
        RenderReport { unsupported }
    }
}
