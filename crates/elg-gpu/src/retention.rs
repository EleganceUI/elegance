//! Keeping GPU resources only while they are in use: released after a time unused, and held to a
//! budget, never counting what the frame being drawn needs.

use std::collections::HashMap;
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
    let before = map.len();
    map.retain(|_, entry| {
        let stamp = stamp(entry);
        stamp.frame == frame || now - stamp.last_used <= limits.max_age
    });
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
        map.remove(&key);
        held -= entry.bytes;
    }
    before - map.len()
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
}
