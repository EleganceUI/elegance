//! The glyph atlas of a device, which every window drawn on it draws its text from.
//!
//! One atlas has one page of glyph fields and one pool of threads that make them, whatever the number of windows:
//! a menu or a tooltip that is a window of its own finds the text of the app made already, where an atlas of its
//! own would make it again, on threads of its own. Each window's renderer is a [`Member`], which is told of what
//! arrives on its own (see [`Subscription`]); the atlas is made again, for every member, when its fonts, its
//! cache or its device change.
//!
//! All of it is used from the render thread. The lock is never contended, and is never held across a submit.

use crate::display::Scene;
use crate::gpu::{
    GlyphAtlas, GlyphMode, GlyphPlacement, GlyphPlacements, GpuContext, Subscription,
};
use elg_text::{FontLibrary, GlyphCache, GlyphKey, Waker};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

/// What an atlas is made from, kept so that it can be made again.
#[derive(Default)]
struct Settings {
    fonts: Option<Arc<FontLibrary>>,
    mode: GlyphMode,
    cache: Option<GlyphCache>,
    waker: Option<Waker>,
    page_limits: Option<(u32, u32)>,
}

#[derive(Default)]
struct Inner {
    settings: Settings,
    /// The generation of the device `atlas` was made for.
    generation: u64,
    /// Made by the first frame that has text, and again when the settings or the device change.
    atlas: Option<GlyphAtlas>,
    /// The places of the members that there are, which an atlas that is made again gives them as they were.
    places: Vec<bool>,
    /// Incremented whenever fonts or cache settings change so windows invalidate cached text.
    epoch: u64,
}

impl Inner {
    /// The atlas, if it was made for the device that `context` is.
    fn current(&mut self, context: &GpuContext) -> Option<&mut GlyphAtlas> {
        if self.generation != context.generation() {
            self.atlas = None;
        }

        self.atlas.as_mut()
    }

    /// The atlas for the device that `context` is, made if there is none. None while there are no fonts.
    fn ensure(&mut self, context: &GpuContext) -> Option<&mut GlyphAtlas> {
        if self.current(context).is_none() {
            let settings = &self.settings;
            let mut atlas = GlyphAtlas::new(
                context,
                settings.fonts.clone()?,
                settings.cache.clone(),
                settings.waker.clone(),
                settings.mode,
            );

            if let Some((initial, max)) = settings.page_limits {
                atlas.limit_page(context, initial, max);
            }

            for (place, taken) in self.places.iter().enumerate() {
                if *taken {
                    atlas.subscribe_at(Subscription::at(place));
                }
            }

            self.generation = context.generation();
            self.atlas = Some(atlas);
        }

        self.atlas.as_mut()
    }
}

/// A glyph atlas that many renderers draw from. Cloning it is another way to reach the same atlas.
#[derive(Clone, Default)]
pub struct SharedAtlas(Arc<Mutex<Inner>>);

impl SharedAtlas {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Whatever panicked while it held the lock left the atlas to be made again, not half changed.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Gives the fonts glyph runs refer to. The atlas is made again, from these, by the next frame that has text.
    pub fn set_fonts(&self, fonts: Arc<FontLibrary>) {
        let mut inner = self.lock();

        inner.settings.fonts = Some(fonts);
        inner.atlas = None;
        inner.epoch = inner.epoch.wrapping_add(1);
    }

    /// Chooses whether frames wait for glyph fields. See [`GlyphMode`].
    pub fn set_mode(&self, mode: GlyphMode) {
        let mut inner = self.lock();

        inner.settings.mode = mode;

        if let Some(atlas) = &mut inner.atlas {
            atlas.set_mode(mode);
        }
    }

    /// Sets the directory glyph fields are kept in between runs, or none.
    pub fn set_cache(&self, cache: Option<GlyphCache>) {
        let mut inner = self.lock();

        inner.settings.cache = cache;
        inner.atlas = None;
        inner.epoch = inner.epoch.wrapping_add(1);
    }

    /// Sets what is called, from a worker thread, when a glyph field is made.
    pub fn set_waker(&self, waker: Option<Waker>) {
        let mut inner = self.lock();

        inner.settings.waker = waker;
        inner.atlas = None;
    }

    /// Gives the page other sides than the usual 512 to 2048, for tests of a page that fills up.
    pub fn set_page_limits(&self, initial: u32, max: u32) {
        let mut inner = self.lock();

        inner.settings.page_limits = Some((initial, max));
        inner.atlas = None;
    }

    /// Makes a renderer a member of the atlas: what arrives is told to it, and ends when it is dropped.
    pub fn join(&self) -> Member {
        let mut inner = self.lock();
        let free = inner.places.iter().position(|taken| !taken);
        let place = free.unwrap_or(inner.places.len());

        if place == inner.places.len() {
            inner.places.push(true);
        } else {
            inner.places[place] = true;
        }

        if let Some(atlas) = &mut inner.atlas {
            atlas.subscribe_at(Subscription::at(place));
        }

        Member {
            atlas: self.clone(),
            who: Subscription::at(place),
        }
    }

    fn leave(&self, who: Subscription) {
        let mut inner = self.lock();

        if let Some(taken) = inner.places.get_mut(who.place()) {
            *taken = false;
        }

        if let Some(atlas) = &mut inner.atlas {
            atlas.unsubscribe(who);
        }
    }

    /// Whether `other` is this same atlas, reached by another handle.
    pub fn same_as(&self, other: &SharedAtlas) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Whether a frame with text has made the atlas, for the device it was made for last.
    pub fn is_made(&self) -> bool {
        self.lock().atlas.is_some()
    }

    /// The page's side, in pixels; none before the atlas is made.
    pub fn side(&self) -> u32 {
        self.lock().atlas.as_ref().map_or(0, GlyphAtlas::side)
    }

    /// How many glyphs are on the page.
    pub fn len(&self) -> usize {
        self.lock().atlas.as_ref().map_or(0, GlyphAtlas::len)
    }

    /// Whether the page holds no glyph.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many fields the worker made from outlines, and how many it read from the disk cache.
    pub fn made_and_loaded(&self) -> (usize, usize) {
        self.lock()
            .atlas
            .as_ref()
            .map_or((0, 0), GlyphAtlas::made_and_loaded)
    }

    /// Where `key` is on the page, if it is.
    pub fn placement(&self, key: &GlyphKey) -> Option<GlyphPlacement> {
        self.lock().atlas.as_ref()?.placement(key)
    }
}

/// A renderer's place in a [`SharedAtlas`].
pub struct Member {
    atlas: SharedAtlas,
    who: Subscription,
}

impl Default for Member {
    /// A member of an atlas of its own, which is what a renderer is until it is given another.
    fn default() -> Self {
        SharedAtlas::default().join()
    }
}

impl Drop for Member {
    fn drop(&mut self) {
        self.atlas.leave(self.who);
    }
}

impl Member {
    /// The atlas this is a member of.
    pub fn atlas(&self) -> &SharedAtlas {
        &self.atlas
    }

    /// Monotonic epoch incremented when the atlas's fonts or cache change.
    pub fn epoch(&self) -> u64 {
        self.atlas.lock().epoch
    }

    /// Whether fields this member waits for are still being made.
    pub fn is_pending(&self) -> bool {
        let inner = self.atlas.lock();

        inner
            .atlas
            .as_ref()
            .is_some_and(|atlas| atlas.is_pending(self.who))
    }

    /// Whether glyphs were put on the page that this member has not taken.
    pub fn has_arrived(&self) -> bool {
        let inner = self.atlas.lock();

        inner
            .atlas
            .as_ref()
            .is_some_and(|atlas| atlas.has_arrived(self.who))
    }

    /// Puts the fields that are done on the page, for every member, and takes what arrived for this one.
    pub fn poll(&self, context: &GpuContext) -> HashSet<GlyphKey> {
        let mut inner = self.atlas.lock();

        let Some(atlas) = inner.current(context) else {
            return HashSet::new();
        };

        atlas.poll(context);
        atlas.take_arrived(self.who)
    }

    /// Puts the scene's glyphs on the page and says where they are. None are, while there are no fonts.
    pub fn prepare(&self, context: &GpuContext, scene: &Scene) -> GlyphPlacements {
        let mut inner = self.atlas.lock();

        match inner.ensure(context) {
            Some(atlas) => atlas.prepare(context, scene, self.who),
            None => GlyphPlacements::new(),
        }
    }

    /// A view of the page, to bind for the quads that draw glyphs; none before the atlas is made.
    pub fn view(&self) -> Option<wgpu::TextureView> {
        self.atlas
            .lock()
            .atlas
            .as_ref()
            .map(|atlas| atlas.view().clone())
    }
}
