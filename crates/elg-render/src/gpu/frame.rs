//! A window's renderer: keeps the previous frame's image and scene so each frame draws only what
//! changed.

use crate::display::{
    Command, Damage, FlatScene, GlyphRun, Scene, VideoFrames, damage_from_flat, damage_in,
    scroll_changes_with,
};
use crate::gpu::{GpuContext, Renderer, Target};
use elg_geometry::Rect;
use elg_text::GlyphKey;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// How many tiles outside what a scroll view shows are drawn in one frame that has nothing else to
/// draw.
const MOST_AHEAD_AT_REST: usize = 4;

/// How many are drawn in the same call as a frame that drew, so scrolling keeps finding the next
/// tiles drawn.
const MOST_AHEAD_AFTER_FRAME: usize = 2;

/// How many such frames may follow one change before the work is left for the next.
const MOST_AHEAD_ROUNDS: u32 = 100;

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
    /// The scene of the last frame, shared with the frame that carried it: kept to see what the next one changes.
    previous: Option<Arc<Scene>>,
    full_redraw: bool,
    frames_drawn: u64,
    generation: u64,
    glyph_epoch: u64,
    /// Set when tiles outside what the scroll views show may still be missing.
    ahead_pending: bool,
    /// How many frames have drawn tiles ahead since the work was last started over.
    ahead_rounds: u32,
    /// How many tiles ahead a frame that drew, and a frame with nothing to draw, may draw.
    ahead_counts: (usize, usize),
    /// The frame each video source had when it was last drawn.
    shown_frames: HashMap<u64, Option<u64>>,
}

impl Default for FrameRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameRenderer {
    /// A renderer with no previous frame, so the first frame draws the whole window.
    pub fn new() -> Self {
        let mut renderer = Renderer::new();

        // The tiles of a scroll view stay good from frame to frame; this renderer says what changed.
        renderer.keep_tiles(true);

        Self {
            renderer,
            image: None,
            previous: None,
            full_redraw: false,
            frames_drawn: 0,
            generation: 0,
            glyph_epoch: 0,
            ahead_pending: false,
            ahead_rounds: 0,
            ahead_counts: (MOST_AHEAD_AFTER_FRAME, MOST_AHEAD_AT_REST),
            shown_frames: HashMap::new(),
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
        if let Some(old) = self.image.take() {
            old.texture.destroy();
        }
        self.previous = None;
    }

    /// The image the last frame left, if any.
    pub fn image(&self) -> Option<&Target> {
        self.image.as_ref()
    }

    /// Whether glyph fields are still being made, so a frame is worth drawing when they are.
    pub fn needs_frame(&self) -> bool {
        self.renderer.glyphs_pending() || self.ahead_pending
    }

    /// Whether glyph fields are still being made. The glyph waker is called when one is.
    pub fn glyphs_in_flight(&self) -> bool {
        self.renderer.glyphs_in_flight()
    }

    /// Whether glyphs have arrived that no frame has drawn the text of yet: a frame is worth drawing.
    pub fn glyphs_arrived(&self) -> bool {
        self.renderer.glyphs_arrived()
    }

    /// Whether tiles outside what the scroll views show may still be missing, so that a frame with
    /// nothing to draw is worth making.
    pub fn tiles_ahead_pending(&self) -> bool {
        self.ahead_pending
    }

    /// Whether drawing `scene` in a window `pixels` wide and high would draw anything, as it
    /// stands. Changes nothing: it is how a window that is not shown learns whether a frame it
    /// does not draw had anything to show.
    pub fn would_draw(&self, scene: &Scene, pixels: (u32, u32)) -> bool {
        let fits = self
            .image
            .as_ref()
            .is_some_and(|image| (image.width, image.height) == pixels);

        self.full_redraw
            || !fits
            || !damage_in(self.previous.as_deref(), scene, &[], pixels).is_empty()
    }

    /// Chooses whether frames wait for glyph fields. See [`GlyphMode`](crate::gpu::GlyphMode).
    pub fn set_glyph_mode(&mut self, mode: crate::gpu::GlyphMode) {
        self.renderer.set_glyph_mode(mode);
    }

    /// Draws text from `atlas`, which the renderers of other windows draw from too, instead of one of its own.
    pub fn share_glyph_atlas(&mut self, atlas: &crate::gpu::SharedAtlas) {
        self.renderer.share_glyph_atlas(atlas);
    }

    /// Reuses the shared quad pipeline across windows on the same device.
    pub fn share_quad_pipeline(
        &mut self,
        quads: &std::sync::Arc<crate::gpu::LazyQuadPipeline>,
        generation: u64,
    ) {
        self.renderer.share_quad_pipeline(quads, generation);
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

    /// The scroll view tiles that are kept.
    pub fn tiles(&self) -> &crate::gpu::TileCache {
        self.renderer.tiles()
    }

    /// How many scroll view tiles a frame needed and drew since this renderer was made.
    pub fn tiles_drawn(&self) -> u64 {
        self.renderer.tiles().drawn()
    }

    /// How many scroll view tiles were drawn ahead of time, in frames that had nothing to draw.
    pub fn tiles_drawn_ahead(&self) -> u64 {
        self.renderer.tiles().drawn_ahead()
    }

    /// The video sources of `videos` whose newest frame is not the one this window last drew.
    fn fresh_sources(&self, videos: &VideoFrames) -> HashSet<u64> {
        videos
            .ids()
            .filter(|(source, frame)| self.shown_frames.get(source) != Some(frame))
            .map(|(source, _)| source)
            .collect()
    }

    /// Sets how many tiles one tile outside what the scroll views show are drawn ahead of time:
    /// at most `after_frame` in the call that draws a frame, and at most `at_rest` in each call
    /// that finds nothing to draw. Zero for both draws none.
    pub fn set_tiles_ahead(&mut self, after_frame: usize, at_rest: usize) {
        self.ahead_counts = (after_frame, at_rest);
    }

    /// Draws up to `most` of the tiles one tile outside what the scroll views show, so that
    /// scrolling finds them drawn.
    fn draw_tiles_ahead(&mut self, context: &GpuContext, scene: &Scene, most: usize) {
        if !self.ahead_pending || most == 0 {
            return;
        }

        let Some(image) = self.image.as_ref() else {
            self.ahead_pending = false;

            return;
        };

        let drawn = self.renderer.draw_tiles_ahead(context, scene, image, most);

        // More may be missing until a pass draws none. Tiles that are released as fast as they are
        // drawn, for lack of budget, would never end, so the rounds are limited.
        self.ahead_rounds += 1;
        self.ahead_pending = drawn > 0 && self.ahead_rounds < MOST_AHEAD_ROUNDS;
    }

    /// Starts the work of drawing tiles ahead over, when `scene` has a scroll view.
    fn start_drawing_ahead(&mut self, scene: &Scene) {
        self.ahead_pending = has_scroll(&scene.commands);
        self.ahead_rounds = 0;
    }

    /// Releases the scroll view tiles that no longer match `scene`: those whose content changed
    /// since the previous frame, whether it is on show or not, and those that waited for glyphs
    /// that have arrived.
    fn release_tiles(&mut self, scene: &Scene, waiting: &Waiting) {
        let kept = self.renderer.tiles().len();

        self.release_changed_tiles(scene, waiting);

        // A tile that was released may be one of those drawn ahead.
        if self.renderer.tiles().len() != kept {
            self.start_drawing_ahead(scene);
        }
    }

    fn release_changed_tiles(&mut self, scene: &Scene, waiting: &Waiting) {
        let Some(previous) = self.previous.as_ref().filter(|_| !self.full_redraw) else {
            self.renderer.release_all_tiles();

            return;
        };

        // Text that waited for glyphs and video that has a new frame are drawn again, wherever
        // the layers around them put them.
        let waited = |command: &Command| waiting.waits(command);

        let changes = scroll_changes_with(Some(previous), scene, &waited);

        self.renderer.release_tiles(&changes);
    }

    /// Draws `scene`: the whole window when there is no previous frame, its size, scale or
    /// background changed, or full redraws are on; otherwise only what differs from the previous
    /// frame.
    pub fn render(&mut self, context: &GpuContext, scene: &Scene) -> FrameOutcome {
        let pixels = (
            (scene.size.width * scene.scale).ceil().max(1.0) as u32,
            (scene.size.height * scene.scale).ceil().max(1.0) as u32,
        );

        // One copy, for a caller that has no shared scene: a frame of the render thread has one.
        self.render_sized(context, &Arc::new(scene.clone()), pixels)
    }

    /// Like [`render`](Self::render), for a window that is `pixels` wide and high. That is the
    /// window's own size, which at a scale that is not whole can differ by a pixel from the
    /// scene's size times the scale rounded up; the image, the damage and the drawing all use it.
    ///
    /// The renderer keeps `scene` itself, not a copy, to compare the next frame with.
    pub fn render_sized(
        &mut self,
        context: &GpuContext,
        scene: &Arc<Scene>,
        pixels: (u32, u32),
    ) -> FrameOutcome {
        self.render_sized_timed(context, scene, pixels, None)
    }

    /// Like [`render_sized`](Self::render_sized), recording optional GPU timestamps into the
    /// frame's single command encoder.
    pub(crate) fn render_sized_timed(
        &mut self,
        context: &GpuContext,
        scene: &Arc<Scene>,
        pixels: (u32, u32),
        timer: Option<&mut crate::gpu::GpuTimer>,
    ) -> FrameOutcome {
        elg_core::elg_zone!("render frame");

        let outcome = self.render_frame(context, scene, (pixels.0.max(1), pixels.1.max(1)), timer);

        // The frames of the video sources are for this frame only.
        self.renderer.set_video_frames(None);

        outcome
    }

    fn render_frame(
        &mut self,
        context: &GpuContext,
        scene: &Arc<Scene>,
        size: (u32, u32),
        timer: Option<&mut crate::gpu::GpuTimer>,
    ) -> FrameOutcome {
        // Glyph fields finished since the last frame: the text that waited for them is redrawn.
        let arrived = {
            elg_core::elg_zone!("poll glyphs");

            self.renderer.poll_glyphs(context)
        };

        // The image and everything in it died with the old device: draw the whole window again.
        let glyph_epoch = self.renderer.glyph_epoch();
        if self.generation != context.generation() || self.glyph_epoch != glyph_epoch {
            self.invalidate();
            self.generation = context.generation();
            self.glyph_epoch = glyph_epoch;
        }

        // The frames of the video sources, taken once: whatever arrives next is for the next frame.
        let videos = VideoFrames::of(scene);
        let fresh = self.fresh_sources(&videos);

        self.renderer.set_video_frames(Some(videos.clone()));

        let waiting = Waiting {
            arrived: &arrived,
            fresh: &fresh,
        };

        {
            elg_core::elg_zone!("release tiles");

            self.release_tiles(scene, &waiting);
        }

        let image_fits = self
            .image
            .as_ref()
            .is_some_and(|image| (image.width, image.height) == size);
        let mut flat_after = None;
        let damage = if self.full_redraw || !image_fits {
            Damage::full_in(size)
        } else {
            let after = FlatScene::of(scene);
            let extra = areas_with(&after, &waiting);
            let damage = damage_from_flat(self.previous.as_deref(), scene, &after, &extra, size);
            flat_after = Some(after);
            damage
        };
        if damage.is_empty() {
            self.previous = Some(Arc::clone(scene));
            self.shown_frames = videos.ids().collect();
            self.draw_tiles_ahead(context, scene, self.ahead_counts.1);

            return FrameOutcome::NoDamage;
        }
        if !image_fits
            && let Some(old) = self
                .image
                .replace(Target::offscreen(context, size.0, size.1))
        {
            old.texture.destroy();
        }
        let image = self.image.as_ref().expect("made above");
        if damage.rects.len() == 1 && damage.area() >= u64::from(size.0) * u64::from(size.1) {
            elg_core::elg_zone!("draw the whole window");

            self.renderer
                .render_with_timer(context, scene, image, timer);
        } else {
            elg_core::elg_zone!("draw the damaged parts");

            self.renderer.render_damage_with_flat(
                context,
                scene,
                image,
                &damage,
                flat_after.as_ref(),
                timer,
            );
        }
        self.previous = Some(Arc::clone(scene));
        self.shown_frames = videos.ids().collect();
        self.frames_drawn += 1;
        {
            elg_core::elg_zone!("tiles ahead");

            self.start_drawing_ahead(scene);
            self.draw_tiles_ahead(context, scene, self.ahead_counts.0);
        }

        FrameOutcome::Drawn(damage)
    }
}

impl Drop for FrameRenderer {
    fn drop(&mut self) {
        if let Some(old) = self.image.take() {
            old.texture.destroy();
        }
    }
}

/// The areas of what `scene` draws that waits for something that arrived since it was drawn.
fn areas_with(after: &FlatScene<'_>, waiting: &Waiting) -> Vec<Rect> {
    if waiting.is_empty() {
        return Vec::new();
    }

    let mut areas = Vec::new();

    for item in &after.items {
        if waiting.waits(item.leaf) {
            areas.push(item.drawn);
        }
    }

    areas
}

/// Whether `run` draws one of the `arrived` glyphs.
fn waits_for(run: &GlyphRun, arrived: &HashSet<GlyphKey>) -> bool {
    run.glyphs
        .iter()
        .any(|glyph| arrived.contains(&crate::gpu::glyph_key(run.font, glyph.glyph, run.kind)))
}

/// Whether any of `commands`, however deep, is a scroll view.
fn has_scroll(commands: &[Command]) -> bool {
    crate::display::any_command(commands, &mut |command| {
        matches!(command, Command::Scroll(_))
    })
}

/// What has arrived since the window was last drawn that things already in its scene wait for.
struct Waiting<'a> {
    /// Glyphs that text drew without, because their fields were not made yet.
    arrived: &'a HashSet<GlyphKey>,
    /// Video sources whose newest frame is not the one drawn.
    fresh: &'a HashSet<u64>,
}

impl Waiting<'_> {
    fn is_empty(&self) -> bool {
        self.arrived.is_empty() && self.fresh.is_empty()
    }

    /// Whether `command` has to be drawn again.
    fn waits(&self, command: &Command) -> bool {
        match command {
            Command::Glyphs(run) => waits_for(run, self.arrived),
            Command::Video(video) => self.fresh.contains(&video.source.id()),
            _ => false,
        }
    }
}
