//! A window's renderer: keeps the previous frame's image and scene so each frame draws only what
//! changed.

use crate::{GpuContext, Renderer, Target};
use elg_display::{Command, Damage, Scene, damage_with, items};
use elg_geometry::Rect;
use elg_text::GlyphKey;
use std::collections::HashSet;

/// What drawing a frame did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameOutcome {
    /// Nothing changed: the frame was neither drawn nor presented.
    NoDamage,
    /// The frame was drawn, inside this damage.
    Drawn(Damage),
}

/// Draws a window's frames into an image it keeps, redrawing only the damage.
pub struct FrameRenderer {
    renderer: Renderer,
    image: Option<Target>,
    previous: Option<Scene>,
    full_redraw: bool,
    frames_drawn: u64,
    generation: u64,
}

impl Default for FrameRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameRenderer {
    /// A renderer with no previous frame, so the first frame draws the whole window.
    pub fn new() -> Self {
        Self {
            renderer: Renderer::new(),
            image: None,
            previous: None,
            full_redraw: false,
            frames_drawn: 0,
            generation: 0,
        }
    }

    /// Gives the renderer the fonts glyph runs refer to.
    pub fn set_fonts(&mut self, fonts: std::sync::Arc<elg_text::FontLibrary>) {
        self.renderer.set_fonts(fonts);
    }

    /// Makes every frame a full redraw, for tests and debugging.
    pub fn set_full_redraw(&mut self, full: bool) {
        self.full_redraw = full;
    }

    /// Forgets the previous frame, so the next one draws the whole window. Call it after the surface
    /// or device is replaced.
    pub fn invalidate(&mut self) {
        self.image = None;
        self.previous = None;
    }

    /// The image the last frame left, if any.
    pub fn image(&self) -> Option<&Target> {
        self.image.as_ref()
    }

    /// Whether glyph fields are still being made, so a frame is worth drawing when they are.
    pub fn needs_frame(&self) -> bool {
        self.renderer.glyphs_pending()
    }

    /// Chooses whether frames wait for glyph fields. See [`GlyphMode`](crate::GlyphMode).
    pub fn set_glyph_mode(&mut self, mode: crate::GlyphMode) {
        self.renderer.set_glyph_mode(mode);
    }

    /// Sets the directory glyph fields are kept in between runs, or none.
    pub fn set_glyph_cache(&mut self, cache: Option<elg_text::GlyphCache>) {
        self.renderer.set_glyph_cache(cache);
    }

    /// Sets what is called, from a worker thread, when a glyph field is made.
    pub fn set_glyph_waker(&mut self, waker: Option<elg_text::Waker>) {
        self.renderer.set_glyph_waker(waker);
    }

    /// How many frames were drawn (frames without damage are not).
    pub fn frames_drawn(&self) -> u64 {
        self.frames_drawn
    }

    /// The renderer underneath, for its caches.
    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    /// Draws `scene`: the whole window when there is no previous frame, its size, scale or
    /// background changed, or full redraws are on; otherwise only what differs from the previous
    /// frame.
    pub fn render(&mut self, context: &GpuContext, scene: &Scene) -> FrameOutcome {
        // Glyph fields finished since the last frame: the text that waited for them is redrawn.
        let arrived = self.renderer.poll_glyphs(context);

        // The image and everything in it died with the old device: draw the whole window again.
        if self.generation != context.generation() {
            self.invalidate();
            self.generation = context.generation();
        }

        let size = (
            (scene.size.width * scene.scale).ceil().max(1.0) as u32,
            (scene.size.height * scene.scale).ceil().max(1.0) as u32,
        );
        let image_fits = self
            .image
            .as_ref()
            .is_some_and(|image| (image.width, image.height) == size);
        let damage = if self.full_redraw || !image_fits {
            Damage::full(scene)
        } else {
            damage_with(self.previous.as_ref(), scene, &areas_with(scene, &arrived))
        };
        if damage.is_empty() {
            self.previous = Some(scene.clone());
            return FrameOutcome::NoDamage;
        }
        if !image_fits {
            self.image = Some(Target::offscreen(context, size.0, size.1));
        }
        let image = self.image.as_ref().expect("made above");
        if damage.rects.len() == 1 && damage.area() >= u64::from(size.0) * u64::from(size.1) {
            self.renderer.render(context, scene, image);
        } else {
            self.renderer.render_damage(context, scene, image, &damage);
        }
        self.previous = Some(scene.clone());
        self.frames_drawn += 1;
        FrameOutcome::Drawn(damage)
    }
}

/// The areas of the glyph runs in `scene` that draw one of the `arrived` glyphs.
fn areas_with(scene: &Scene, arrived: &HashSet<GlyphKey>) -> Vec<Rect> {
    if arrived.is_empty() {
        return Vec::new();
    }

    let mut areas = Vec::new();

    for item in items(scene) {
        let Command::Glyphs(run) = item.leaf else {
            continue;
        };

        let waited = run
            .glyphs
            .iter()
            .any(|glyph| arrived.contains(&crate::glyph_key(run.font, glyph.glyph, run.kind)));

        if waited {
            areas.push(item.drawn);
        }
    }

    areas
}
