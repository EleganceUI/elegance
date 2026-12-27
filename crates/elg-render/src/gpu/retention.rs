//! Keeping GPU resources only while they are in use: released after a time unused, and held to a
//! budget, never counting what the frame being drawn needs.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// What an entry in a cache records for [`evict`].
#[derive(Debug, Clone, Copy)]
pub struct Stamp {
    /// When the entry was last used, in seconds.
    pub last_used: f64,
    /// The frame that last used it.
    pub frame: u64,
    /// Bytes of GPU memory it holds.
    pub bytes: u64,
}

impl Stamp {
    /// A stamp for an entry just used in `frame` at `now`.
    pub fn new(frame: u64, now: f64, bytes: u64) -> Self {
        Self {
            last_used: now,
            frame,
            bytes,
        }
    }

    /// Marks the entry used again.
    pub fn touch(&mut self, frame: u64, now: f64) {
        self.last_used = now;
        self.frame = frame;
    }
}

/// How long entries may sit unused, and how much memory unused ones may hold.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Seconds an entry may go unused before it is released.
    pub max_age: f64,
    /// Bytes that entries the frame does not need may hold.
    pub budget: u64,
}

/// Releases the entries of `map` that no frame has used for `limits.max_age`, then the least
/// recently used until what the frame being drawn does not need fits `limits.budget`. Entries
/// stamped with `frame` are needed and never released. Returns how many were released.
pub fn evict<K: Clone + Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    stamp: impl Fn(&V) -> Stamp,
    frame: u64,
    now: f64,
    limits: Limits,
) -> usize {
    evict_with(map, stamp, frame, now, limits, |_| {})
}

/// Like [`evict`], passing each released value to `on_evict` so GPU resources can be explicitly
/// destroyed instead of waiting on garbage collection.
pub(crate) fn evict_with<K: Clone + Eq + Hash, V>(
    map: &mut HashMap<K, V>,
    stamp: impl Fn(&V) -> Stamp,
    frame: u64,
    now: f64,
    limits: Limits,
    mut on_evict: impl FnMut(V),
) -> usize {
    let expired: Vec<K> = map
        .iter()
        .filter(|(_, entry)| {
            let stamp = stamp(entry);
            stamp.frame != frame && now - stamp.last_used > limits.max_age
        })
        .map(|(k, _)| k.clone())
        .collect();
    let mut released = 0;
    for key in expired {
        if let Some(value) = map.remove(&key) {
            on_evict(value);
            released += 1;
        }
    }
    let mut idle: Vec<(K, Stamp)> = map
        .iter()
        .filter(|(_, v)| stamp(v).frame != frame)
        .map(|(k, v)| (k.clone(), stamp(v)))
        .collect();
    let mut held: u64 = idle.iter().map(|(_, s)| s.bytes).sum();
    idle.sort_by(|a, b| a.1.last_used.total_cmp(&b.1.last_used));
    for (key, entry) in idle {
        if held <= limits.budget {
            break;
        }
        if let Some(value) = map.remove(&key) {
            on_evict(value);
            released += 1;
        }
        held -= entry.bytes;
    }
    released
}

/// An entry that the frame being drawn does not need, as a shared budget sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Idle {
    pub last_used: f64,
    pub bytes: u64,
    /// Names the entry to its cache, for [`Retained::release`].
    pub id: u64,
}

/// A name for a key that is the same for equal keys.
pub fn key_id<K: Hash>(key: &K) -> u64 {
    use std::hash::Hasher;

    let mut hasher = std::collections::hash_map::DefaultHasher::new();

    key.hash(&mut hasher);
    hasher.finish()
}

/// A cache of intermediate images whose unused entries count against one budget with other
/// caches' entries.
pub trait Retained {
    /// Releases the entries no frame has used for too long. Returns how many.
    fn age_out(&mut self) -> usize;

    /// The entries the frame being drawn does not need.
    fn idle(&self) -> Vec<Idle>;

    /// Releases the entries named by `ids`, which came from [`idle`](Self::idle).
    fn release(&mut self, ids: &HashSet<u64>);
}

/// Releases what has aged out of each cache, then the least recently used idle entries of all of
/// them together until what is left idle fits `budget`. Returns how many were released.
pub fn share_budget(caches: &mut [&mut dyn Retained], budget: u64) -> usize {
    let mut released: usize = caches.iter_mut().map(|cache| cache.age_out()).sum();

    let mut idle: Vec<(usize, Idle)> = caches
        .iter()
        .enumerate()
        .flat_map(|(index, cache)| cache.idle().into_iter().map(move |entry| (index, entry)))
        .collect();

    let mut held: u64 = idle.iter().map(|(_, entry)| entry.bytes).sum();

    idle.sort_by(|a, b| a.1.last_used.total_cmp(&b.1.last_used));

    let mut gone: Vec<HashSet<u64>> = caches.iter().map(|_| HashSet::new()).collect();

    for (index, entry) in idle {
        if held <= budget {
            break;
        }

        gone[index].insert(entry.id);
        held -= entry.bytes;
        released += 1;
    }

    for (cache, ids) in caches.iter_mut().zip(&gone) {
        if !ids.is_empty() {
            cache.release(ids);
        }
    }

    released
}

/// [`Retained::age_out`] for a map of entries with stamps.
pub fn age_out_map<K, V>(
    map: &mut HashMap<K, V>,
    stamp: impl Fn(&V) -> Stamp,
    frame: u64,
    now: f64,
    max_age: f64,
) -> usize {
    let before = map.len();

    map.retain(|_, entry| {
        let stamp = stamp(entry);

        stamp.frame == frame || now - stamp.last_used <= max_age
    });

    before - map.len()
}

/// [`Retained::idle`] for a map of entries with stamps.
pub fn idle_of_map<K: Hash, V>(
    map: &HashMap<K, V>,
    stamp: impl Fn(&V) -> Stamp,
    frame: u64,
) -> Vec<Idle> {
    map.iter()
        .map(|(key, entry)| (key_id(key), stamp(entry)))
        .filter(|(_, stamp)| stamp.frame != frame)
        .map(|(id, stamp)| Idle {
            last_used: stamp.last_used,
            bytes: stamp.bytes,
            id,
        })
        .collect()
}

/// [`Retained::release`] for a map of entries.
pub fn release_from_map<K: Hash, V>(map: &mut HashMap<K, V>, ids: &HashSet<u64>) {
    map.retain(|key, _| !ids.contains(&key_id(key)));
}

struct FrameBudgetEntry<V> {
    value: V,
    last_frame: u64,
    bytes: u64,
}

/// Frame-stamped GPU resource cache that expires entries idle for more than a frame threshold and
/// evicts the oldest non-current-frame entries until total bytes fit within a budget.
pub(crate) struct FrameBudgetCache<K, V> {
    entries: HashMap<K, FrameBudgetEntry<V>>,
    total_bytes: u64,
}

impl<K, V> Default for FrameBudgetCache<K, V> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
        }
    }
}

impl<K: Eq + Hash + Copy, V> FrameBudgetCache<K, V> {
    /// Looks up `key` and stamps it with `frame` when found.
    pub(crate) fn get_mut(&mut self, key: &K, frame: u64) -> Option<&mut V> {
        let entry = self.entries.get_mut(key)?;
        entry.last_frame = frame;
        Some(&mut entry.value)
    }

    /// Looks up `key`, verifies `matches`, and stamps it with `frame` only on a verified hit.
    pub(crate) fn get_if(
        &mut self,
        key: &K,
        frame: u64,
        matches: impl FnOnce(&V) -> bool,
    ) -> Option<&V> {
        let entry = self.entries.get_mut(key)?;
        if !matches(&entry.value) {
            return None;
        }
        entry.last_frame = frame;
        Some(&entry.value)
    }

    /// Inserts `value` stamped with `frame` and `bytes`, returning any previously stored value.
    pub(crate) fn insert(&mut self, key: K, value: V, frame: u64, bytes: u64) -> Option<V> {
        let prev = self.entries.insert(
            key,
            FrameBudgetEntry {
                value,
                last_frame: frame,
                bytes,
            },
        );
        if let Some(old) = &prev {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        prev.map(|old| old.value)
    }

    /// Drops entries idle for more than `max_idle_frames`, then evicts the oldest entries not used
    /// in `current_frame` until `total_bytes <= budget`, passing each evicted value to `on_evict`.
    pub(crate) fn evict(
        &mut self,
        current_frame: u64,
        max_idle_frames: u64,
        budget: u64,
        mut on_evict: impl FnMut(V),
    ) {
        let expired: Vec<K> = self
            .entries
            .iter()
            .filter(|(_, entry)| current_frame.saturating_sub(entry.last_frame) > max_idle_frames)
            .map(|(key, _)| *key)
            .collect();
        for key in expired {
            if let Some(entry) = self.entries.remove(&key) {
                self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
                on_evict(entry.value);
            }
        }
        while self.total_bytes > budget {
            let Some(oldest) = self
                .entries
                .iter()
                .filter(|(_, entry)| entry.last_frame != current_frame)
                .min_by_key(|(_, entry)| entry.last_frame)
                .map(|(key, _)| *key)
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(entry.bytes);
                on_evict(entry.value);
            }
        }
    }

    /// Removes every entry and passes its value to `on_evict`.
    pub(crate) fn clear(&mut self, mut on_evict: impl FnMut(V)) {
        for (_, entry) in self.entries.drain() {
            on_evict(entry.value);
        }
        self.total_bytes = 0;
    }

    #[cfg(test)]
    pub(crate) fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entries: &[(u32, f64, u64, u64)]) -> HashMap<u32, Stamp> {
        entries
            .iter()
            .map(|&(key, last, frame, bytes)| {
                (
                    key,
                    Stamp {
                        last_used: last,
                        frame,
                        bytes,
                    },
                )
            })
            .collect()
    }

    const LIMITS: Limits = Limits {
        max_age: 5.0,
        budget: 100,
    };

    #[test]
    fn entries_unused_for_too_long_are_released_but_not_the_ones_this_frame_needs() {
        let mut entries = map(&[
            (1, 0.0, 3, 10),
            (2, 94.0, 3, 10),
            (3, 96.0, 2, 10),
            (4, 0.0, 10, 10),
        ]);
        let released = evict(&mut entries, |s| *s, 10, 100.0, LIMITS);
        let mut left: Vec<u32> = entries.keys().copied().collect();
        left.sort();
        assert_eq!(
            (released, left),
            (2, vec![3, 4]),
            "1 and 2 are too old; 4 is needed by this frame however old"
        );
    }

    #[test]
    fn the_budget_releases_the_least_recently_used_first_and_ignores_needed_entries() {
        let mut entries = map(&[
            (1, 90.0, 5, 60),
            (2, 95.0, 5, 60),
            (3, 99.0, 5, 60),
            (4, 50.0, 9, 1000),
        ]);
        evict(&mut entries, |s| *s, 9, 100.0, LIMITS);
        let mut left: Vec<u32> = entries.keys().copied().collect();
        left.sort();
        assert_eq!(
            left,
            vec![3, 4],
            "60 + 60 + 60 is over 100: the oldest two go; the needed 1000 does not count"
        );
    }

    #[test]
    fn nothing_is_released_when_everything_is_fresh_and_small() {
        let mut entries = map(&[(1, 99.0, 5, 10), (2, 99.5, 6, 10)]);
        assert_eq!(evict(&mut entries, |s| *s, 7, 100.0, LIMITS), 0);
    }

    struct Fake(HashMap<u32, Stamp>);

    impl Retained for Fake {
        fn age_out(&mut self) -> usize {
            age_out_map(&mut self.0, |s| *s, 10, 100.0, 5.0)
        }

        fn idle(&self) -> Vec<Idle> {
            idle_of_map(&self.0, |s| *s, 10)
        }

        fn release(&mut self, ids: &HashSet<u64>) {
            release_from_map(&mut self.0, ids);
        }
    }

    fn fake(entries: &[(u32, f64, u64, u64)]) -> Fake {
        Fake(map(entries))
    }

    #[test]
    fn caches_share_one_budget_and_the_oldest_idle_entry_of_any_goes_first() {
        // (key, last used, frame, bytes): each cache alone is under 100, together they are not.
        let mut masks = fake(&[(1, 98.0, 9, 60), (2, 96.0, 9, 30)]);
        let mut tiles = fake(&[(1, 97.0, 9, 60), (2, 99.0, 9, 30)]);

        let released = share_budget(&mut [&mut masks, &mut tiles], 100);

        // 180 bytes idle, 100 allowed: the oldest (masks 2 at 96) and the next (tiles 1 at 97).
        assert_eq!(released, 2);
        assert!(!masks.0.contains_key(&2));
        assert!(!tiles.0.contains_key(&1));
        assert!(masks.0.contains_key(&1) && tiles.0.contains_key(&2));
    }

    #[test]
    fn entries_the_frame_uses_and_entries_in_budget_stay_and_old_ones_age_out() {
        let mut masks = fake(&[(1, 99.0, 10, 500), (2, 50.0, 9, 1)]);
        let mut tiles = fake(&[(1, 99.0, 9, 40)]);

        let released = share_budget(&mut [&mut masks, &mut tiles], 100);

        assert_eq!(released, 1, "only the old mask aged out");
        assert!(
            masks.0.contains_key(&1),
            "the frame's own entry stays whatever its size"
        );
        assert!(tiles.0.contains_key(&1));
    }

    #[test]
    fn frame_budget_cache_expires_idle_entries_and_evicts_oldest_over_budget() {
        let mut cache: FrameBudgetCache<u32, &'static str> = FrameBudgetCache::default();
        cache.insert(1, "expired", 1, 40);
        cache.insert(2, "older", 8, 60);
        cache.insert(3, "newer", 9, 60);
        cache.insert(4, "current", 10, 500);

        let mut evicted = Vec::new();
        cache.evict(10, 5, 560, |value| evicted.push(value));

        assert_eq!(evicted, vec!["expired", "older"]);
        assert_eq!(cache.total_bytes(), 560);
        assert!(cache.get_if(&3, 10, |v| *v == "newer").is_some());
        assert!(cache.get_if(&4, 10, |v| *v == "current").is_some());
    }

    #[test]
    fn frame_budget_cache_only_touches_when_predicate_matches() {
        let mut cache: FrameBudgetCache<u32, &'static str> = FrameBudgetCache::default();
        cache.insert(1, "expected", 1, 50);

        assert!(cache.get_if(&1, 10, |v| *v == "mismatch").is_none());

        let mut evicted = Vec::new();
        cache.evict(10, 5, 100, |v| evicted.push(v));
        assert_eq!(evicted, vec!["expected"]);
        assert_eq!(cache.total_bytes(), 0);
    }
}
