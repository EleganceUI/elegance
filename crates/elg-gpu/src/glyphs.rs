//! The glyph atlas: one page of distance fields that text is drawn from.
//!
//! The page grows by copying itself into a bigger texture on the GPU, so no copy of its pixels is
//! kept in memory; what the CPU keeps is only where each glyph is and how its image sits against
//! the pen.

use crate::GpuContext;
use elg_display::{Command, Scene};
use elg_text::{
    AtlasPacker, FIELD_EM_PIXELS, FieldKind, FontId, FontLibrary, GlyphKey, Placed, Slot,
};
use std::collections::HashMap;

/// The format of the page: four 8-bit channels holding distances, not colours, so no sRGB.
const ATLAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Where a glyph's field is on the page and how it sits against the pen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphPlacement {
    /// The field's rectangle on the page, in pixels.
    pub slot: Slot,
    /// How far the field's left edge is right of the pen, in ems.
    pub left: f32,
    /// How far the field's top edge is above the baseline, in ems.
    pub top: f32,
}

impl GlyphPlacement {
    /// The field's rectangle for text of `size` points with the pen at the origin and the baseline
    /// at y = 0, y growing downward: `(x, y, width, height)`.
    pub fn quad(&self, size: f32) -> (f32, f32, f32, f32) {
        let per_pixel = size / FIELD_EM_PIXELS;

        (
            self.left * size,
            -self.top * size,
            self.slot.width as f32 * per_pixel,
            self.slot.height as f32 * per_pixel,
        )
    }
}

/// The placements of the glyphs one frame draws.
pub type GlyphPlacements = HashMap<GlyphKey, GlyphPlacement>;

/// What is known about a glyph without its pixels.
#[derive(Debug, Clone, Copy)]
enum Known {
    /// It has no outline (a space) or could not be made: nothing to draw.
    Nothing,
    /// It is on the page.
    Placed(GlyphPlacement),
}

/// The atlas page and what is on it.
pub struct GlyphAtlas {
    packer: AtlasPacker,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    known: HashMap<GlyphKey, Known>,
}

fn make_page(context: &GpuContext, side: u32) -> wgpu::Texture {
    context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("glyph atlas"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: ATLAS_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

impl GlyphAtlas {
    /// An empty page at the starting size.
    pub fn new(context: &GpuContext) -> Self {
        let packer = AtlasPacker::new();
        let texture = make_page(context, packer.side());
        let view = texture.create_view(&Default::default());

        Self {
            packer,
            texture,
            view,
            known: HashMap::new(),
        }
    }

    /// A view of the page, for binding.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// The page's side, in pixels.
    pub fn side(&self) -> u32 {
        self.packer.side()
    }

    /// How many glyphs are on the page.
    pub fn len(&self) -> usize {
        self.packer.len()
    }

    /// Whether the page holds no glyph.
    pub fn is_empty(&self) -> bool {
        self.packer.is_empty()
    }

    /// Doubles the page by copying the old one into the top-left of a new texture, so every glyph
    /// stays where it is.
    fn grow(&mut self, context: &GpuContext, side: u32) {
        let old_side = self.texture.width();
        let bigger = make_page(context, side);

        let mut encoder = context
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("grow glyph atlas"),
            });

        encoder.copy_texture_to_texture(
            self.texture.as_image_copy(),
            bigger.as_image_copy(),
            wgpu::Extent3d {
                width: old_side,
                height: old_side,
                depth_or_array_layers: 1,
            },
        );

        context.queue.submit([encoder.finish()]);

        self.view = bigger.create_view(&Default::default());
        self.texture = bigger;
    }

    /// Writes a field's pixels into its slot.
    fn upload(&self, context: &GpuContext, slot: Slot, rgba: &[u8]) {
        context.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: slot.x,
                    y: slot.y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(slot.width * 4),
                rows_per_image: Some(slot.height),
            },
            wgpu::Extent3d {
                width: slot.width,
                height: slot.height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Makes sure the glyph is on the page, generating its field if it is new.
    fn ensure(&mut self, context: &GpuContext, fonts: &FontLibrary, key: GlyphKey) {
        if self.known.contains_key(&key) {
            return;
        }

        let Some(field) = fonts.glyph_field(key.font, key.glyph, key.kind) else {
            self.known.insert(key, Known::Nothing);

            return;
        };

        let placed = self.packer.place(key, field.width, field.height);

        let slot = match placed {
            Placed::Fits(slot) => slot,
            Placed::Grew(side, slot) => {
                self.grow(context, side);

                slot
            }
            Placed::StartedOver(slot) => {
                // Everything else on the page is gone: glyphs that are needed again are placed
                // again, from scratch.
                self.known.clear();

                slot
            }
            Placed::TooLarge => {
                self.known.insert(key, Known::Nothing);

                return;
            }
        };

        self.upload(context, slot, &field.rgba);

        let placement = GlyphPlacement {
            slot,
            left: field.left,
            top: field.top,
        };

        self.known.insert(key, Known::Placed(placement));
    }

    /// Where `key` is on the page, if it is.
    pub fn placement(&self, key: &GlyphKey) -> Option<GlyphPlacement> {
        match self.known.get(key) {
            Some(Known::Placed(placement)) => Some(*placement),
            _ => None,
        }
    }

    /// Makes sure every glyph `scene` draws is on the page and returns where each is.
    ///
    /// The page may start over while this runs, which loses glyphs placed earlier in the same call,
    /// so the glyphs are made twice over: the second time only fills in those that were lost. A
    /// scene that needs more than the page can hold draws the glyphs that fit.
    pub fn prepare(
        &mut self,
        context: &GpuContext,
        fonts: &FontLibrary,
        scene: &Scene,
    ) -> GlyphPlacements {
        let keys = glyphs_in(&scene.commands);

        for _ in 0..2 {
            for key in &keys {
                self.ensure(context, fonts, *key);
            }
        }

        let mut placements = GlyphPlacements::new();

        for key in keys {
            if let Some(placement) = self.placement(&key) {
                placements.insert(key, placement);
            }
        }

        placements
    }
}

/// Every glyph key in the commands, once each, in order of first use.
fn glyphs_in(commands: &[Command]) -> Vec<GlyphKey> {
    let mut keys = Vec::new();

    collect_glyphs(commands, &mut keys);

    keys
}

fn collect_glyphs(commands: &[Command], keys: &mut Vec<GlyphKey>) {
    for command in commands {
        match command {
            Command::Glyphs(run) => {
                for glyph in &run.glyphs {
                    let key = key(run.font, glyph.glyph, run.kind);

                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
            Command::Clip(clip) => collect_glyphs(&clip.children, keys),
            Command::Scroll(scroll) => collect_glyphs(&scroll.children, keys),
            Command::Layer(layer) => {
                collect_glyphs(&layer.children, keys);

                if let Some(mask) = &layer.mask {
                    collect_glyphs(mask, keys);
                }
            }
            _ => {}
        }
    }
}

/// The atlas key of a glyph of a run.
pub fn key(font: FontId, glyph: u32, kind: FieldKind) -> GlyphKey {
    GlyphKey { font, glyph, kind }
}
