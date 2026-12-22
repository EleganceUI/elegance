//! The glyph atlas: one page of distance fields that text is drawn from.
//!
//! The page grows by copying itself into a bigger texture on the GPU, so no copy of its pixels is
//! kept in memory; what the CPU keeps is only where each glyph is and how its image sits against
//! the pen. Fields are made by worker threads, with a disk cache in front of them.

use crate::display::{Command, Scene};
use crate::gpu::GpuContext;
use elg_text::{
    AtlasPacker, FIELD_EM_PIXELS, FieldKind, FontId, FontLibrary, GlyphCache, GlyphField, GlyphKey,
    GlyphWorker, Placed, Slot, Waker,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// The format of the page: four 8-bit channels holding distances, not colours, so no sRGB.
const ATLAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// How long a blocking frame waits for its glyphs.
const BLOCKING_LIMIT: Duration = Duration::from_secs(5);

/// What a frame does about glyphs whose fields are not made yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlyphMode {
    /// Wait, up to a bound, until the fields the frame needs are made. Frames come out the same
    /// every time, which tests and golden images need.
    #[default]
    Blocking,

    /// Draw without them and carry on; they appear in a later frame, and the waker says when.
    Background,

    /// Draw without them as `Background` does, but a frame that asks for fields waits up to this long
    /// for them first, so that text that is new to the page is mostly there in the frame that shows
    /// it, and not a frame or two after.
    Held(Duration),
}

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

    /// Its field was made but the page had no room and nothing to spare. It is asked for again
    /// when the page starts over.
    Unfit,
}

/// Who looks at the atlas: a window's renderer. What reached the page is told to each one on its own, as
/// it is drawn from, and one that has not looked yet is told of it when it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Subscription(usize);

impl Subscription {
    /// The subscription at place `place`, which a holder of the atlas has chosen.
    pub(crate) fn at(place: usize) -> Self {
        Self(place)
    }

    pub(crate) fn place(self) -> usize {
        self.0
    }
}

/// What the atlas tells one subscriber.
#[derive(Default)]
struct Subscriber {
    /// Glyphs put on the page since this one last took them: the text of its windows that waited for them is
    /// drawn again.
    arrived: HashSet<GlyphKey>,

    /// The glyphs of the scene this one last prepared that were not on the page then.
    waiting: HashSet<GlyphKey>,
}

/// The atlas page and what is on it.
pub struct GlyphAtlas {
    packer: AtlasPacker,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    known: HashMap<GlyphKey, Known>,
    worker: GlyphWorker,
    mode: GlyphMode,

    /// Keys asked of the worker and not yet back, with the order they were asked in.
    pending: HashMap<GlyphKey, u64>,

    /// How many keys have been asked for.
    asked: u64,

    /// Those the atlas tells of what reaches it, by their `Subscription`; a place that was given up is none.
    subscribers: Vec<Option<Subscriber>>,

    /// Set when a field found the page full at its largest size.
    full: bool,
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

/// How many threads make glyph fields: a few, leaving the rest of the machine to everything else.
fn worker_threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());

    (cores / 2).clamp(1, 4)
}

impl GlyphAtlas {
    /// An empty page at the starting size, whose fields are made from `fonts`.
    pub fn new(
        context: &GpuContext,
        fonts: Arc<FontLibrary>,
        cache: Option<GlyphCache>,
        waker: Option<Waker>,
        mode: GlyphMode,
    ) -> Self {
        let packer = AtlasPacker::new();
        let texture = make_page(context, packer.side());
        let view = texture.create_view(&Default::default());

        Self {
            packer,
            texture,
            view,
            known: HashMap::new(),
            worker: GlyphWorker::new(fonts, cache, worker_threads(), waker),
            mode,
            pending: HashMap::new(),
            asked: 0,
            subscribers: Vec::new(),
            full: false,
        }
    }

    /// Gives the page other sides than the usual 512 to 2048, for tests of a page that fills up.
    /// Call it before anything is drawn.
    pub fn limit_page(&mut self, context: &GpuContext, initial: u32, max: u32) {
        self.packer = AtlasPacker::with_sides(initial, max);
        self.texture = make_page(context, initial);
        self.view = self.texture.create_view(&Default::default());
        self.known.clear();
    }

    /// Chooses whether frames wait for glyphs.
    pub fn set_mode(&mut self, mode: GlyphMode) {
        self.mode = mode;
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

    /// Subscribes a renderer: what arrives is told to it from now on. It has the first place that is free.
    pub fn subscribe(&mut self) -> Subscription {
        let free = self.subscribers.iter().position(Option::is_none);
        let place = free.unwrap_or(self.subscribers.len());

        self.subscribe_at(Subscription(place));

        Subscription(place)
    }

    /// Subscribes at `who`, which a holder of the atlas has chosen: one that is made again has the same ones.
    pub(crate) fn subscribe_at(&mut self, who: Subscription) {
        if self.subscribers.len() <= who.0 {
            self.subscribers.resize_with(who.0 + 1, || None);
        }

        self.subscribers[who.0] = Some(Subscriber::default());
    }

    /// Ends the subscription: nothing more is told to it, and its place is free.
    pub fn unsubscribe(&mut self, who: Subscription) {
        if let Some(place) = self.subscribers.get_mut(who.0) {
            *place = None;
        }
    }

    fn subscriber(&self, who: Subscription) -> Option<&Subscriber> {
        self.subscribers.get(who.0)?.as_ref()
    }

    fn subscriber_mut(&mut self, who: Subscription) -> Option<&mut Subscriber> {
        self.subscribers.get_mut(who.0)?.as_mut()
    }

    /// Whether fields that `who` waits for are still being made.
    pub fn is_pending(&self, who: Subscription) -> bool {
        self.subscriber(who).is_some_and(|subscriber| {
            subscriber
                .waiting
                .iter()
                .any(|key| self.pending.contains_key(key))
        })
    }

    /// How many fields the worker made from outlines, and how many it read from the disk cache.
    pub fn made_and_loaded(&self) -> (usize, usize) {
        (self.worker.generated(), self.worker.loaded())
    }

    /// Whether glyphs were put on the page that [`take_arrived`](Self::take_arrived) has not given
    /// `who` yet.
    pub fn has_arrived(&self, who: Subscription) -> bool {
        self.subscriber(who)
            .is_some_and(|subscriber| !subscriber.arrived.is_empty())
    }

    /// The glyphs that were put on the page since `who` last asked.
    pub fn take_arrived(&mut self, who: Subscription) -> HashSet<GlyphKey> {
        self.subscriber_mut(who)
            .map(|subscriber| std::mem::take(&mut subscriber.arrived))
            .unwrap_or_default()
    }

    /// Where `key` is on the page, if it is.
    pub fn placement(&self, key: &GlyphKey) -> Option<GlyphPlacement> {
        match self.known.get(key) {
            Some(Known::Placed(placement)) => Some(*placement),
            _ => None,
        }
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

        {
            elg_core::elg_zone!("gpu submit: glyph page");

            context.queue.submit([encoder.finish()]);
        }
        context.checkpoint(format_args!("glyphs"));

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

    /// Puts a finished field on the page. A glyph with none (a space) is remembered as nothing to
    /// draw; one that does not fit the full page is remembered as unfit and `full` is set.
    fn place_field(&mut self, context: &GpuContext, key: GlyphKey, field: Option<GlyphField>) {
        let Some(field) = field else {
            self.known.insert(key, Known::Nothing);

            return;
        };

        let placed = self.packer.try_place(key, field.width, field.height);

        // The packer grows its side while looking for room, even when it then finds none.
        let side = self.packer.side();

        if side > self.texture.width() {
            self.grow(context, side);
        }

        let slot = match placed {
            Some(Placed::Fits(slot) | Placed::Grew(_, slot)) => slot,
            Some(Placed::TooLarge) => {
                self.known.insert(key, Known::Nothing);

                return;
            }
            Some(Placed::StartedOver(_)) | None => {
                self.known.insert(key, Known::Unfit);
                self.full = true;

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

        for subscriber in self.subscribers.iter_mut().flatten() {
            if subscriber.waiting.remove(&key) {
                subscriber.arrived.insert(key);
            }
        }
    }

    /// Empties the page, with fresh zeroed pixels so nothing of what was on it can bleed into a
    /// glyph's edge, and forgets every glyph.
    ///
    /// The glyphs that had arrived for `who` are forgotten, as this frame of its asks for what it needs again.
    /// What had arrived for the others is not: their text that waited for those glyphs has still not been
    /// drawn again, and it would never be if they were told of nothing. A glyph that is not on the page now
    /// costs them one drawing of that text, which asks for it again.
    fn start_over(&mut self, context: &GpuContext, who: Subscription) {
        self.packer.clear();
        self.known.clear();

        if let Some(subscriber) = self.subscriber_mut(who) {
            subscriber.arrived.clear();
        }

        self.texture = make_page(context, self.packer.side());
        self.view = self.texture.create_view(&Default::default());
    }

    /// Puts every field the worker has finished on the page.
    pub fn poll(&mut self, context: &GpuContext) {
        let mut done = self.worker.take_done();

        // Workers finish in any order. Placing in the order the glyphs were asked for makes the
        // page, and what is left out when it is full, the same every time.
        done.sort_by_key(|(key, _)| self.pending.get(key).copied().unwrap_or(u64::MAX));

        for (key, field) in done {
            self.pending.remove(&key);

            self.place_field(context, key, field);
        }
    }

    /// Asks for the fields of `keys` that are neither on the page nor already asked for.
    /// Returns the ones it asked for now.
    fn request_missing(&mut self, keys: &[GlyphKey]) -> Vec<GlyphKey> {
        let mut asked = Vec::new();

        for key in keys {
            if self.known.contains_key(key) || self.pending.contains_key(key) {
                continue;
            }

            self.pending.insert(*key, self.asked);
            self.asked += 1;
            self.worker.request(*key);
            asked.push(*key);
        }

        asked
    }

    /// Makes sure every glyph `scene` draws is on the page, or on its way, and returns where each
    /// that is on it is.
    ///
    /// In blocking mode it waits (to a bound) for the fields to be made. When the page is full at
    /// its largest size it starts over once, if it holds glyphs this scene does not need; if all
    /// of it is this scene's, the glyphs that do not fit are left out, the same ones every frame,
    /// rather than the page being cleared over and over.
    pub fn prepare(
        &mut self,
        context: &GpuContext,
        scene: &Scene,
        who: Subscription,
    ) -> GlyphPlacements {
        let keys = glyphs_in(&scene.commands);

        // The glyphs this frame asks for first: no earlier frame drew text without them.
        let mut fresh = Vec::new();

        self.fill(context, &keys, &mut fresh);

        // A glyph that did not fit earlier is a reason to look at the page again.
        let unfit = keys
            .iter()
            .any(|key| matches!(self.known.get(key), Some(Known::Unfit)));

        if self.full || unfit {
            self.full = false;

            let needed: HashSet<GlyphKey> = keys.iter().copied().collect();

            let holds_others = self
                .known
                .iter()
                .any(|(key, known)| matches!(known, Known::Placed(_)) && !needed.contains(key));

            if holds_others {
                self.start_over(context, who);
                self.fill(context, &keys, &mut fresh);
            }

            self.full = false;
        }

        // One that was made before this frame ends is drawn by it, and no frame is owed for its
        // arrival. (A held frame waits for them; the others come in between the polls.)
        if let Some(subscriber) = self.subscriber_mut(who) {
            for key in &fresh {
                subscriber.arrived.remove(key);
            }
        }

        let mut placements = GlyphPlacements::new();
        let mut waiting = HashSet::new();

        for key in keys {
            match self.placement(&key) {
                Some(placement) => {
                    placements.insert(key, placement);
                }
                None => {
                    waiting.insert(key);
                }
            }
        }

        if let Some(subscriber) = self.subscriber_mut(who) {
            subscriber.waiting = waiting;
        }

        placements
    }

    /// Asks for the glyphs of `keys` that are missing and, when blocking, waits for them.
    fn fill(&mut self, context: &GpuContext, keys: &[GlyphKey], fresh: &mut Vec<GlyphKey>) {
        self.poll(context);

        let asked = self.request_missing(keys);
        let any = !asked.is_empty();

        fresh.extend(asked);

        match self.mode {
            GlyphMode::Blocking => {
                self.worker.wait_idle(BLOCKING_LIMIT);
            }
            GlyphMode::Held(hold) if any => {
                elg_core::elg_zone!("glyph hold");

                self.worker.wait_idle(hold);
            }
            GlyphMode::Held(_) | GlyphMode::Background => {}
        }

        self.poll(context);
    }
}

/// Every glyph key in the commands, once each, in order of first use.
fn glyphs_in(commands: &[Command]) -> Vec<GlyphKey> {
    let mut keys = Vec::new();
    let mut seen = HashSet::new();

    collect_glyphs(commands, &mut keys, &mut seen);

    keys
}

fn collect_glyphs(commands: &[Command], keys: &mut Vec<GlyphKey>, seen: &mut HashSet<GlyphKey>) {
    for command in commands {
        match command {
            Command::Glyphs(run) => {
                for glyph in &run.glyphs {
                    let key = key(run.font, glyph.glyph, run.kind);

                    if seen.insert(key) {
                        keys.push(key);
                    }
                }
            }
            Command::Clip(clip) => collect_glyphs(&clip.children, keys, seen),
            Command::Scroll(scroll) => collect_glyphs(&scroll.children, keys, seen),
            Command::Layer(layer) => {
                collect_glyphs(&layer.children, keys, seen);

                if let Some(mask) = &layer.mask {
                    collect_glyphs(mask, keys, seen);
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
