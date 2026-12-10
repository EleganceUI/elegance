//! What is kept of what is made for glyphs: by bytes, the one used longest ago let go first.

use crate::FontId;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What is known of one glyph of each font that something was made for: the thing, or `None` for a
/// glyph that has none, how many bytes it takes and when it was used last.
type Remembered<V> = (Option<Arc<V>>, usize, u64);

struct Known<V> {
    glyphs: HashMap<(FontId, u32), Remembered<V>>,
    /// Counts the uses, to tell the one that was used longest ago.
    clock: u64,
    /// The bytes of what is kept, and the most that are.
    bytes: usize,
    budget: usize,
}

impl<V> Known<V> {
    /// Lets go of what was used longest ago until what is kept fits the budget, though always
    /// keeping `newest`, however large.
    fn trim(&mut self, newest: (FontId, u32)) {
        while self.bytes > self.budget {
            let oldest = self
                .glyphs
                .iter()
                .filter(|(key, _)| **key != newest)
                .min_by_key(|(_, (_, _, used))| *used)
                .map(|(key, _)| *key);
            let Some(oldest) = oldest else {
                break;
            };

            if let Some((_, size, _)) = self.glyphs.remove(&oldest) {
                self.bytes -= size;
            }
        }
    }
}

/// A cache of what is made for glyphs, by font and glyph, kept to `BUDGET` bytes unless it is told
/// otherwise. What is let go is made again when it is asked for.
pub(crate) struct ByteLru<V, const BUDGET: usize> {
    known: Mutex<Known<V>>,
}

impl<V, const BUDGET: usize> Default for ByteLru<V, BUDGET> {
    fn default() -> Self {
        Self {
            known: Mutex::new(Known {
                glyphs: HashMap::new(),
                clock: 0,
                bytes: 0,
                budget: BUDGET,
            }),
        }
    }
}

impl<V, const BUDGET: usize> ByteLru<V, BUDGET> {
    /// What is known of the glyph: the thing, or none for a glyph that has none.
    pub(crate) fn get(&self, key: (FontId, u32)) -> Option<Option<Arc<V>>> {
        let mut known = self.known.lock().ok()?;

        known.clock += 1;

        let now = known.clock;
        let (value, _, used) = known.glyphs.get_mut(&key)?;

        *used = now;

        Some(value.clone())
    }

    /// Keeps what was made, which takes `bytes`.
    pub(crate) fn put(&self, key: (FontId, u32), value: Option<Arc<V>>, bytes: usize) {
        let Ok(mut known) = self.known.lock() else {
            return;
        };

        known.clock += 1;

        let now = known.clock;

        if let Some((_, before, _)) = known.glyphs.insert(key, (value, bytes, now)) {
            known.bytes -= before;
        }

        known.bytes += bytes;
        known.trim(key);
    }

    pub(crate) fn set_budget(&self, bytes: usize) {
        let Ok(mut known) = self.known.lock() else {
            return;
        };

        known.budget = bytes;

        // What is over the budget goes, the oldest first, but not what was used last.
        let newest = known
            .glyphs
            .iter()
            .max_by_key(|(_, (_, _, used))| *used)
            .map(|(key, _)| *key);

        if let Some(newest) = newest {
            known.trim(newest);
        }
    }

    /// How many glyphs are known.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.known.lock().map_or(0, |known| known.glyphs.len())
    }
}
