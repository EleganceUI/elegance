//! Drawing a scene into a target.

use crate::quad::{Draw, Run};
use crate::{
    Blur, Blurred, Channels, Effects, GpuContext, LazyQuadPipeline, MASK_SAMPLES, MaskKey,
    MipPipeline, PathMasks, Plan, QuadBatch, Source, TARGET_FORMAT, Target, TextureCache,
    build_plan, build_plan_in, clear_color,
};
use crate::{Kind, QuadInstance, ReaderSpec};
use elg_display::{Damage, Scene};
use elg_geometry::Rect;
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
    InnerShadow(u32),
}

/// What the frame's earlier passes made, by layer: the layer's image (blurred if it is), the blurred
/// alpha for its drop shadow, and for its inner shadow the blurred inverse alpha with the raw image.
#[derive(Default)]
struct Done {
    layers: HashMap<u32, wgpu::BindGroup>,
    shadows: HashMap<u32, wgpu::BindGroup>,
    inner: HashMap<u32, (wgpu::BindGroup, wgpu::BindGroup)>,
}

/// Draws scenes. Pipelines are created when a frame first needs them.
#[derive(Default)]
pub struct Renderer {
    quads: LazyQuadPipeline,
    mips: OnceLock<MipPipeline>,
    textures: TextureCache,
    masks: PathMasks,
    blur: Blur,
    frame: u64,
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
    fn runs(&mut self, context: &GpuContext, batch: &QuadBatch, done: &Done) -> Vec<Run> {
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
                Source::LayerInnerShadow(id) => RunKey::InnerShadow(*id),
            });
            let index = index as u32;
            if let Some(run) = runs.last_mut()
                && key == current
            {
                run.instances.end = index + 1;
                continue;
            }
            let mut second = None;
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
                Some(Source::Layer(id)) => done.layers.get(id).cloned(),
                Some(Source::LayerShadow(id)) => done.shadows.get(id).cloned(),
                Some(Source::LayerInnerShadow(id)) => done.inner.get(id).map(|(blurred, raw)| {
                    second = Some(raw.clone());
                    blurred.clone()
                }),
                None => None,
            };
            // A texture that cannot be made leaves the blank one bound, which is transparent, so
            // its instances draw nothing.
            runs.push(Run {
                instances: index..index + 1,
                image: group,
                second,
            });
            current = key;
        }
        runs
    }

    /// A bind group for sampling `view` with the quad pipeline's sampler.
    fn bind(&self, context: &GpuContext, view: &wgpu::TextureView) -> wgpu::BindGroup {
        let quad = self.quads.get(context);
        context
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("image"),
                layout: &quad.image_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&quad.sampler),
                    },
                ],
            })
    }

    /// Copies `region` of `texture` into a texture of its own and, for a backdrop, blurs it.
    fn snapshot(
        &mut self,
        context: &GpuContext,
        texture: &wgpu::Texture,
        spec: ReaderSpec,
        keep: &mut Vec<Blurred>,
    ) -> wgpu::BindGroup {
        let size = (spec.region.width as u32, spec.region.height as u32);
        let copy = context.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("snapshot"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("snapshot"),
            });
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: spec.region.x as u32,
                    y: spec.region.y as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &copy,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
        );
        context.queue.submit([encoder.finish()]);
        let view = copy.create_view(&Default::default());
        if spec.sigma <= 0.0 {
            return self.bind(context, &view);
        }
        // What lies past the window's edge repeats it, so the edges do not darken.
        let layout = self.quads.get(context).image_layout.clone();
        let blurred = self.blur.blur(
            context,
            &layout,
            &view,
            size,
            spec.sigma,
            Channels::Color,
            true,
        );
        let group = self.bind(context, &blurred.view);
        keep.push(blurred);
        group
    }

    /// Clears `rect` of the image to `color` and nothing outside it: the previous frame's pixels
    /// there are zeroed through the masking blend, then the colour is drawn over them.
    fn clear_region(
        &mut self,
        context: &GpuContext,
        view: &wgpu::TextureView,
        size: (u32, u32),
        rect: [u32; 4],
        color: [f32; 4],
    ) {
        let area = [
            rect[0] as f32,
            rect[1] as f32,
            rect[2] as f32,
            rect[3] as f32,
        ];
        let quad = |color: [f32; 4]| QuadInstance {
            rect: area,
            color,
            clip_rect: area,
            clip_scissor: area,
            ..QuadInstance::new(Kind::Rect)
        };
        let draw = |instance: &QuadInstance, masking| {
            let draw = Draw {
                instances: std::slice::from_ref(instance),
                stops: &[],
                runs: &[Run {
                    instances: 0..1,
                    image: None,
                    second: None,
                }],
                second: None,
                masking,
                scissor: Some(rect),
            };
            self.quads
                .get(context)
                .draw(context, view, size, None, &draw);
        };
        draw(&quad([0.0; 4]), true);
        draw(&quad(color), false);
    }

    /// Draws one pass's instances into `texture`. An instance that reads what the pass drew so far
    /// starts a new part of the pass, after the region it reads has been copied out.
    #[allow(clippy::too_many_arguments)]
    fn render_pass(
        &mut self,
        context: &GpuContext,
        texture: &wgpu::Texture,
        view: &wgpu::TextureView,
        size: (u32, u32),
        clear: [f32; 4],
        region: Option<[u32; 4]>,
        batch: &QuadBatch,
        done: &Done,
        keep: &mut Vec<Blurred>,
    ) {
        if let Some(rect) = region {
            self.clear_region(context, view, size, rect, clear);
        }
        let runs = self.runs(context, batch, done);
        let count = batch.instances.len();
        let mut start = 0;
        while start < count || start == 0 {
            let reader = batch.readers.get(start).copied().flatten();
            let end = (start + 1..count)
                .find(|&i| batch.readers.get(i).is_some_and(Option::is_some))
                .unwrap_or(count);
            // A first instance that reads the image finds it cleared, not blank.
            if start == 0 && reader.is_some() && region.is_none() {
                let empty = Draw {
                    instances: &[],
                    stops: &[],
                    runs: &[],
                    second: None,
                    masking: false,
                    scissor: None,
                };
                self.quads
                    .get(context)
                    .draw(context, view, size, Some(clear), &empty);
            }
            let second = reader.map(|spec| self.snapshot(context, texture, spec, keep));
            // The runs that fall in this part, numbered from its first instance.
            let part: Vec<Run> = runs
                .iter()
                .filter(|run| run.instances.start < end as u32 && run.instances.end > start as u32)
                .map(|run| Run {
                    instances: run.instances.start.max(start as u32) - start as u32
                        ..run.instances.end.min(end as u32) - start as u32,
                    image: run.image.clone(),
                    second: run.second.clone(),
                })
                .collect();
            let draw = Draw {
                instances: &batch.instances[start..end],
                stops: &batch.stops,
                runs: &part,
                second: second.as_ref(),
                masking: false,
                scissor: region,
            };
            // The first part clears the image; the rest draw over it.
            let load = if start == 0 && reader.is_none() && region.is_none() {
                Some(clear)
            } else {
                None
            };
            self.quads
                .get(context)
                .draw(context, view, size, load, &draw);
            if end >= count {
                break;
            }
            start = end;
        }
    }

    /// Keeps only what `mask`'s alpha leaves of `image`, by drawing the mask over it with the
    /// masking blend.
    fn apply_mask(&mut self, context: &GpuContext, image: &Target, mask: &wgpu::BindGroup) {
        let size = (image.width as f32, image.height as f32);
        let everything = [0.0, 0.0, size.0, size.1];
        let quad = QuadInstance {
            rect: everything,
            shape: everything,
            color: [0.0, 0.0, 0.0, 1.0],
            params: [0.0, Kind::Layer as u32 as f32, 0.0, 1.0],
            clip_rect: everything,
            clip_scissor: everything,
            ..QuadInstance::default()
        };
        let runs = [Run {
            instances: 0..1,
            image: Some(mask.clone()),
            second: None,
        }];
        let draw = Draw {
            instances: &[quad],
            stops: &[],
            runs: &runs,
            second: None,
            masking: true,
            scissor: None,
        };
        self.quads.get(context).draw(
            context,
            &image.view,
            (image.width, image.height),
            None,
            &draw,
        );
    }

    /// Draws all of `scene` into `target`, clearing it to the scene's background first.
    pub fn render(&mut self, context: &GpuContext, scene: &Scene, target: &Target) -> RenderReport {
        self.begin_frame();
        let plan = build_plan(scene, context.effects());
        let report = self.run_plan(context, scene, &plan, target, None);
        self.end_frame();
        report
    }

    fn begin_frame(&mut self) {
        self.frame += 1;
        let now = elg_core::seconds_now();
        self.textures.begin_frame(self.frame, now);
        self.masks.begin_frame(self.frame, now);
    }

    /// Releases what no frame has used for too long, or that is over budget, leaving what this
    /// frame drew with.
    fn end_frame(&mut self) {
        self.textures.end_frame();
        self.masks.end_frame();
    }

    /// Draws only the `damage` of `scene` into `target`, which holds the previous frame; everything
    /// else keeps its pixels. Each rectangle is drawn with layers, masks and paths made for it alone.
    pub fn render_damage(
        &mut self,
        context: &GpuContext,
        scene: &Scene,
        target: &Target,
        damage: &Damage,
    ) -> RenderReport {
        self.begin_frame();
        let mut report = RenderReport::default();
        for rect in &damage.rects {
            let area = Rect::new(
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            );
            let plan = build_plan_in(scene, context.effects(), Some(area));
            let part = self.run_plan(
                context,
                scene,
                &plan,
                target,
                Some([rect.x as u32, rect.y as u32, rect.width, rect.height]),
            );
            report.unsupported += part.unsupported;
        }
        self.end_frame();
        report
    }

    fn run_plan(
        &mut self,
        context: &GpuContext,
        scene: &Scene,
        plan: &Plan,
        target: &Target,
        region: Option<[u32; 4]>,
    ) -> RenderReport {
        let mut done = Done::default();
        // Kept until the frame is submitted: bind groups hold only views.
        let mut images = Vec::new();
        let mut blurs = Vec::new();
        let mut unsupported = 0;
        for pass in &plan.passes {
            unsupported += pass.batch.unsupported;
            let Some(id) = pass.layer else {
                let clear = clear_color(scene.background);
                self.render_pass(
                    context,
                    &target.texture,
                    &target.view,
                    (target.width, target.height),
                    clear,
                    region,
                    &pass.batch,
                    &done,
                    &mut blurs,
                );
                continue;
            };
            let limit = context.device.limits().max_texture_dimension_2d;
            if pass.size.0 > limit || pass.size.1 > limit {
                elg_core::log_error(&format!(
                    "a layer of {}x{} pixels is too large to draw",
                    pass.size.0, pass.size.1
                ));
                continue;
            }
            let image = Target::offscreen(context, pass.size.0, pass.size.1);
            self.render_pass(
                context,
                &image.texture,
                &image.view,
                pass.size,
                [0.0; 4],
                None,
                &pass.batch,
                &done,
                &mut blurs,
            );
            if let Some(mask) = pass.mask.and_then(|id| done.layers.get(&id)).cloned() {
                self.apply_mask(context, &image, &mask);
            }
            let layout = self.quads.get(context).image_layout.clone();
            // A blurred layer is sampled from its blurred image instead.
            let blurred = pass.blur.map(|b| {
                self.blur.blur(
                    context,
                    &layout,
                    &image.view,
                    pass.size,
                    b.sigma,
                    Channels::Color,
                    b.clamp_edges,
                )
            });
            let group = self.bind(context, blurred.as_ref().map_or(&image.view, |b| &b.view));
            done.layers.insert(id, group);
            blurs.extend(blurred);
            if let Some(sigma) = pass.shadow_blur {
                let alpha = self.blur.blur(
                    context,
                    &layout,
                    &image.view,
                    pass.size,
                    sigma,
                    Channels::Alpha,
                    false,
                );
                done.shadows.insert(id, self.bind(context, &alpha.view));
                blurs.push(alpha);
            }
            if let Some(sigma) = pass.inner_shadow_blur {
                let inverse = self.blur.blur(
                    context,
                    &layout,
                    &image.view,
                    pass.size,
                    sigma,
                    Channels::InverseAlpha,
                    false,
                );
                done.inner.insert(
                    id,
                    (
                        self.bind(context, &inverse.view),
                        self.bind(context, &image.view),
                    ),
                );
                blurs.push(inverse);
            }
            images.push(image);
        }
        drop((images, blurs));
        RenderReport { unsupported }
    }
}
