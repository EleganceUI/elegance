//! Making glyph fields on worker threads, with the disk cache in front.
//!
//! Nothing here touches a cache file or reads a font's whole data on the thread that asks: the
//! requester only queues keys and later collects what is done. Where no thread can be started, as on
//! the web, the worker is inline: the fields are made on the thread that collects them.

use crate::{CacheKey, FontLibrary, GlyphCache, GlyphField, GlyphKey};
use std::collections::{HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Called, from a worker thread, when a field is done. It only wakes the thread that draws.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct State {
    pending: VecDeque<GlyphKey>,
    in_flight: HashSet<GlyphKey>,
    done: Vec<(GlyphKey, Option<GlyphField>)>,
    /// All keys currently present in `pending`, `in_flight`, or `done`, for O(1) deduplication.
    known: HashSet<GlyphKey>,
    shutting_down: bool,
}

struct Shared {
    state: Mutex<State>,
    work: Condvar,
    idle: Condvar,
    fonts: Arc<FontLibrary>,
    cache: Option<GlyphCache>,
    waker: Option<Waker>,
    generated: AtomicUsize,
    loaded: AtomicUsize,
}

/// A pool of threads that make glyph fields, or, with none, a queue that is made when it is collected.
pub struct GlyphWorker {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl GlyphWorker {
    /// Starts `threads` workers (at least one) that make fields from `fonts`, trying `cache` first
    /// and storing what they make there. Where no thread starts, the worker is inline, as made by
    /// [`inline`](Self::inline).
    pub fn new(
        fonts: Arc<FontLibrary>,
        cache: Option<GlyphCache>,
        threads: usize,
        waker: Option<Waker>,
    ) -> Self {
        let shared = Self::shared(fonts, cache, waker);

        let threads = (0..threads.max(1))
            .filter_map(|index| {
                let shared = shared.clone();

                std::thread::Builder::new()
                    .name(format!("elg-glyphs-{index}"))
                    .spawn(move || run(&shared))
                    .ok()
            })
            .collect();

        Self { shared, threads }
    }

    /// A worker with no threads: what is asked for is made, on the calling thread, when the fields
    /// that are done are taken or the worker is waited for. It is for a thread that cannot start
    /// others, and for tests. The waker is not called: the thread that takes the fields is the one
    /// that made them.
    pub fn inline(fonts: Arc<FontLibrary>, cache: Option<GlyphCache>) -> Self {
        Self {
            shared: Self::shared(fonts, cache, None),
            threads: Vec::new(),
        }
    }

    fn shared(
        fonts: Arc<FontLibrary>,
        cache: Option<GlyphCache>,
        waker: Option<Waker>,
    ) -> Arc<Shared> {
        Arc::new(Shared {
            state: Mutex::new(State::default()),
            work: Condvar::new(),
            idle: Condvar::new(),
            fonts,
            cache,
            waker,
            generated: AtomicUsize::new(0),
            loaded: AtomicUsize::new(0),
        })
    }

    /// Queues `key`, unless it is already queued, being made or waiting to be collected.
    pub fn request(&self, key: GlyphKey) {
        let mut state = lock(&self.shared.state);

        if state.known.insert(key) {
            state.pending.push_back(key);
            self.shared.work.notify_one();
        }
    }

    /// Takes the fields that are done: each key with its field, or `None` for a glyph that has no
    /// outline or could not be made. An inline worker makes what is queued first.
    pub fn take_done(&self) -> Vec<(GlyphKey, Option<GlyphField>)> {
        self.make_queued();

        let mut state = lock(&self.shared.state);
        let done = std::mem::take(&mut state.done);
        for (key, _) in &done {
            state.known.remove(key);
        }
        done
    }

    /// Whether this worker has no threads, and so makes fields when they are taken.
    pub fn is_inline(&self) -> bool {
        self.threads.is_empty()
    }

    /// Makes what is queued, on this thread, when this worker has no threads of its own.
    fn make_queued(&self) {
        if !self.is_inline() {
            return;
        }

        elg_core::elg_zone!("glyph fields");

        loop {
            let Some(key) = lock(&self.shared.state).pending.pop_front() else {
                return;
            };

            // As a thread would: a panic leaves the glyph without a field.
            let field = catch_unwind(AssertUnwindSafe(|| make(&self.shared, key))).unwrap_or(None);

            lock(&self.shared.state).done.push((key, field));
        }
    }

    /// Whether anything is queued or being made.
    pub fn is_busy(&self) -> bool {
        let state = lock(&self.shared.state);

        !state.pending.is_empty() || !state.in_flight.is_empty()
    }

    /// Waits until nothing is queued or being made, or `limit` has passed. Returns whether it is
    /// idle. An inline worker makes what is queued, which takes as long as it takes: it has no clock
    /// to hold it to `limit`, and none to read where `Instant` cannot be.
    pub fn wait_idle(&self, limit: Duration) -> bool {
        if self.is_inline() {
            self.make_queued();

            return true;
        }

        let deadline = Instant::now().checked_add(limit);
        let mut state = lock(&self.shared.state);

        while !state.pending.is_empty() || !state.in_flight.is_empty() {
            state = match deadline {
                Some(deadline) => {
                    let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                        return false;
                    };
                    self.shared
                        .idle
                        .wait_timeout(state, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
                None => self
                    .shared
                    .idle
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner()),
            };
        }

        true
    }

    /// How many fields were made from outlines.
    pub fn generated(&self) -> usize {
        self.shared.generated.load(Ordering::Relaxed)
    }

    /// How many fields were read from the disk cache.
    pub fn loaded(&self) -> usize {
        self.shared.loaded.load(Ordering::Relaxed)
    }
}

impl Drop for GlyphWorker {
    fn drop(&mut self) {
        {
            let mut state = lock(&self.shared.state);

            // What is still queued is dropped; a field already being made is finished, which takes
            // milliseconds.
            let state = &mut *state;
            state.shutting_down = true;
            for key in state.pending.drain(..) {
                state.known.remove(&key);
            }
        }

        self.shared.work.notify_all();

        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn run(shared: &Shared) {
    loop {
        let key = {
            let mut state = lock(&shared.state);

            loop {
                if state.shutting_down {
                    return;
                }

                if let Some(key) = state.pending.pop_front() {
                    state.in_flight.insert(key);

                    break key;
                }

                state = shared.work.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        };

        // A panic in making, hashing or the cache files leaves the glyph without a field instead
        // of leaving this thread dead with the key in flight.
        let field = catch_unwind(AssertUnwindSafe(|| make(shared, key))).unwrap_or(None);

        {
            let mut state = lock(&shared.state);

            state.in_flight.remove(&key);
            state.done.push((key, field));

            if state.pending.is_empty() && state.in_flight.is_empty() {
                shared.idle.notify_all();
            }
        }

        if let Some(waker) = &shared.waker {
            waker();
        }
    }
}

/// The cache's version of a field, or a freshly made one that is then stored.
fn make(shared: &Shared, key: GlyphKey) -> Option<GlyphField> {
    // A font whose outlines are not here yet has no field to make, and none to keep or look for.
    if shared.fonts.outlines_pending(key.font) {
        return None;
    }

    let cache_key = shared.cache.as_ref().and_then(|_| {
        let font = shared.fonts.data_hash(key.font)?;

        Some(CacheKey {
            font,
            glyph: key.glyph,
            kind: key.kind,
        })
    });

    if let (Some(cache), Some(cache_key)) = (&shared.cache, cache_key)
        && let Some(field) = cache.load(cache_key)
    {
        shared.loaded.fetch_add(1, Ordering::Relaxed);

        return Some(field);
    }

    let made = shared.fonts.glyph_field(key.font, key.glyph, key.kind);

    shared.generated.fetch_add(1, Ordering::Relaxed);

    if let (Some(cache), Some(cache_key), Some(field)) = (&shared.cache, cache_key, &made) {
        cache.store(cache_key, field);
    }

    made
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::library;
    use crate::{FieldKind, FontId};

    fn key(font: FontId, glyph: u32) -> GlyphKey {
        GlyphKey {
            font,
            glyph,
            kind: FieldKind::Multi,
        }
    }

    /// The glyph ids of the letters of `text`.
    fn glyphs_of(library: &FontLibrary, font: FontId, text: &str) -> Vec<u32> {
        library
            .shape(font, text, 16.0)
            .unwrap()
            .glyphs
            .iter()
            .map(|g| g.glyph)
            .collect()
    }

    fn collect(worker: &GlyphWorker, count: usize) -> Vec<(GlyphKey, Option<GlyphField>)> {
        let mut done = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(20);

        while done.len() < count && Instant::now() < deadline {
            done.extend(worker.take_done());
            std::thread::sleep(Duration::from_millis(2));
        }

        done
    }

    #[test]
    fn requested_fields_arrive_and_match_what_the_library_makes() {
        let (library, regular, _) = library();
        let ids = glyphs_of(&library, regular, "Hel");
        let worker = GlyphWorker::new(Arc::new(library), None, 2, None);

        for id in &ids {
            worker.request(key(regular, *id));
        }

        let done = collect(&worker, ids.len());

        assert_eq!(done.len(), ids.len());
        assert!(done.iter().all(|(_, field)| field.is_some()));
        assert_eq!(worker.generated(), ids.len());
        assert_eq!(worker.loaded(), 0);
    }

    #[test]
    fn an_inline_worker_makes_the_fields_when_they_are_taken() {
        let (library, regular, _) = library();
        let ids = glyphs_of(&library, regular, "Hel");
        let fonts = Arc::new(library);
        let worker = GlyphWorker::inline(fonts.clone(), None);

        for id in &ids {
            worker.request(key(regular, *id));
        }

        assert!(worker.is_inline());
        assert!(worker.is_busy(), "nothing is made until it is taken");

        let done = worker.take_done();

        assert_eq!(done.len(), ids.len());
        assert!(!worker.is_busy());
        assert_eq!(worker.generated(), ids.len());

        for (key, field) in &done {
            let made = fonts.glyph_field(key.font, key.glyph, key.kind);

            assert_eq!(field.is_some(), made.is_some());
        }
    }

    #[test]
    fn waiting_for_an_inline_worker_makes_what_is_queued_and_does_not_wait_for_a_clock() {
        let (library, regular, _) = library();
        let id = glyphs_of(&library, regular, "H")[0];
        let worker = GlyphWorker::inline(Arc::new(library), None);

        worker.request(key(regular, id));

        assert!(worker.wait_idle(Duration::ZERO));
        assert_eq!(worker.take_done().len(), 1);
    }

    #[test]
    fn asking_again_for_a_key_in_progress_or_waiting_makes_it_once() {
        let (library, regular, _) = library();
        let id = glyphs_of(&library, regular, "H")[0];
        let worker = GlyphWorker::new(Arc::new(library), None, 1, None);

        for _ in 0..5 {
            worker.request(key(regular, id));
        }

        assert!(worker.wait_idle(Duration::from_secs(20)));

        // Done but not collected: still not made again.
        worker.request(key(regular, id));

        assert!(worker.wait_idle(Duration::from_secs(20)));
        assert_eq!(worker.generated(), 1);
        assert_eq!(worker.take_done().len(), 1);
    }

    #[test]
    fn a_glyph_of_a_font_waiting_for_its_outlines_arrives_as_none_and_is_made_when_they_are_there()
    {
        let mut library = FontLibrary::new();
        let ids = library
            .register_described_without_outlines(
                include_bytes!("../tests/data/NotoSans-Regular-metrics.ttf").as_slice(),
                0,
            )
            .unwrap();
        let glyph = glyphs_of(&library, ids[0], "a")[0];
        let library = Arc::new(library);
        let dir = std::env::temp_dir().join(format!("elg-pending-outlines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let worker = GlyphWorker::new(library.clone(), Some(GlyphCache::new(&dir)), 1, None);

        worker.request(key(ids[0], glyph));

        let done = collect(&worker, 1);

        assert!(done[0].1.is_none());
        assert_eq!(worker.loaded(), 0);
        assert_eq!(worker.generated(), 0, "nothing was tried");

        library
            .provide_outlines(&ids, crate::tests::REGULAR)
            .unwrap();
        worker.request(key(ids[0], glyph));

        let done = collect(&worker, 1);

        assert!(done[0].1.is_some(), "made once the outlines are there");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_glyph_without_an_outline_arrives_as_none() {
        let (library, regular, _) = library();
        let space = glyphs_of(&library, regular, " ")[0];
        let worker = GlyphWorker::new(Arc::new(library), None, 1, None);

        worker.request(key(regular, space));

        let done = collect(&worker, 1);

        assert_eq!(done.len(), 1);
        assert!(done[0].1.is_none());
    }

    #[test]
    fn a_second_run_reads_fields_from_the_disk_cache_instead_of_making_them() {
        let (library, regular, _) = library();
        let library = Arc::new(library);
        let ids = glyphs_of(&library, regular, "Cache");

        let dir = std::env::temp_dir().join(format!("elg-worker-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let first = GlyphWorker::new(library.clone(), Some(GlyphCache::new(&dir)), 2, None);

        for id in &ids {
            first.request(key(regular, *id));
        }

        let made = collect(&first, ids.len());

        assert!(first.generated() > 0);
        assert_eq!(first.loaded(), 0);
        drop(first);

        let second = GlyphWorker::new(library, Some(GlyphCache::new(&dir)), 2, None);

        for id in &ids {
            second.request(key(regular, *id));
        }

        let again = collect(&second, ids.len());

        assert_eq!(second.generated(), 0, "everything came from disk");
        assert_eq!(second.loaded(), ids.len());

        let by_key = |mut list: Vec<(GlyphKey, Option<GlyphField>)>| {
            list.sort_by_key(|(key, _)| key.glyph);

            list
        };

        assert_eq!(by_key(made), by_key(again), "and is the same field");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_waker_is_called_as_fields_finish_and_dropping_does_not_hang() {
        let (library, regular, _) = library();
        let ids = glyphs_of(&library, regular, "abcdefghijklmnopqrstuvwxyz");

        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();

        let waker: Waker = Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });

        let worker = GlyphWorker::new(Arc::new(library), None, 1, Some(waker));

        for id in &ids {
            worker.request(key(regular, *id));
        }

        // Dropped while most of the queue is still waiting.
        let started = Instant::now();
        drop(worker);

        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(wakes.load(Ordering::Relaxed) <= ids.len());
    }

    #[test]
    fn a_font_the_library_does_not_have_arrives_as_none_and_the_worker_goes_on() {
        let (library, regular, _) = library();
        let id = glyphs_of(&library, regular, "A")[0];
        let worker = GlyphWorker::new(Arc::new(library), None, 1, None);

        worker.request(key(FontId(77), 3));
        worker.request(key(regular, id));

        let done = collect(&worker, 2);

        assert_eq!(done.len(), 2);
        assert!(
            done.iter()
                .any(|(k, field)| k.font == FontId(77) && field.is_none())
        );
        assert!(
            done.iter()
                .any(|(k, field)| k.font == regular && field.is_some())
        );
    }
}
