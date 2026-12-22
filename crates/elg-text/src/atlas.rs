//! Packing glyph fields into an atlas page.
//!
//! The page starts small and doubles when a glyph does not fit, until it reaches its largest side.
//! Growing keeps every glyph where it is, so rectangles handed out earlier stay valid. Only a page
//! that is full at its largest size is cleared and started over.

use crate::{FieldKind, FontId};
use std::collections::HashMap;

/// The side the page starts with, in pixels.
pub const INITIAL_SIDE: u32 = 512;
/// The largest side the page may have, in pixels.
pub const MAX_SIDE: u32 = 2048;

/// Pixels left empty between glyphs, so filtering at one glyph's edge does not reach the next.
const GAP: u32 = 1;

/// What identifies a glyph in the atlas: its font, glyph and the kind of field it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub font: FontId,
    /// The glyph index.
    pub glyph: u32,
    /// The kind of distance field.
    pub kind: FieldKind,
}

/// Where a glyph's field is in the page, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A row of glyphs: they share its top and the row's height.
#[derive(Debug, Clone, Copy)]
struct Shelf {
    y: u32,
    height: u32,
    next_x: u32,
}

/// What placing a glyph did to the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// The glyph fits at this slot in the page as it is.
    Fits(Slot),
    /// The page doubled to this side, then the glyph fit at this slot.
    Grew(u32, Slot),
    /// The page was full at its largest side: everything was cleared, and the glyph is at this slot.
    StartedOver(Slot),
    /// The glyph is larger than the page can ever be.
    TooLarge,
}

/// The layout of an atlas page: where each glyph's field goes.
#[derive(Debug)]
pub struct AtlasPacker {
    side: u32,
    max_side: u32,
    shelves: Vec<Shelf>,
    slots: HashMap<GlyphKey, Slot>,
}

impl Default for AtlasPacker {
    fn default() -> Self {
        Self::new()
    }
}

impl AtlasPacker {
    /// A page of [`INITIAL_SIDE`] that may grow to [`MAX_SIDE`].
    pub fn new() -> Self {
        Self::with_sides(INITIAL_SIDE, MAX_SIDE)
    }

    /// A page of `initial` that may grow to `max`, for tests of small pages.
    pub fn with_sides(initial: u32, max: u32) -> Self {
        let max_side = max.max(initial);
        let side = if max_side > 0 { initial.max(1) } else { 0 };
        Self {
            side,
            max_side,
            shelves: Vec::new(),
            slots: HashMap::new(),
        }
    }

    /// The page's side, in pixels.
    pub fn side(&self) -> u32 {
        self.side
    }

    /// How many glyphs are placed.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether no glyph is placed.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Where `key` is, if it is placed.
    pub fn get(&self, key: &GlyphKey) -> Option<Slot> {
        self.slots.get(key).copied()
    }

    /// Finds room for a field of `width` by `height` pixels for `key` and records it. A glyph that
    /// is already placed keeps its slot.
    pub fn place(&mut self, key: GlyphKey, width: u32, height: u32) -> Placed {
        if let Some(slot) = self.get(&key) {
            return Placed::Fits(slot);
        }

        if self.max_side == 0 || width > self.max_side || height > self.max_side {
            return Placed::TooLarge;
        }

        let mut grew_to = None;

        loop {
            if let Some(slot) = self.find_room(width, height) {
                self.slots.insert(key, slot);

                return match grew_to {
                    Some(side) => Placed::Grew(side, slot),
                    None => Placed::Fits(slot),
                };
            }

            if self.side < self.max_side {
                self.side = self.side.saturating_mul(2).min(self.max_side);
                grew_to = Some(self.side);
            } else {
                return self.start_over(key, width, height);
            }
        }
    }

    /// Like [`place`](Self::place), but a page that is full at its largest side is left as it is:
    /// `None` instead of clearing it. The caller decides whether starting over is worth it.
    pub fn try_place(&mut self, key: GlyphKey, width: u32, height: u32) -> Option<Placed> {
        if let Some(slot) = self.get(&key) {
            return Some(Placed::Fits(slot));
        }

        if self.max_side == 0 || width > self.max_side || height > self.max_side {
            return Some(Placed::TooLarge);
        }

        let mut grew_to = None;

        loop {
            if let Some(slot) = self.find_room(width, height) {
                self.slots.insert(key, slot);

                return Some(match grew_to {
                    Some(side) => Placed::Grew(side, slot),
                    None => Placed::Fits(slot),
                });
            }

            if self.side >= self.max_side {
                return None;
            }

            self.side = self.side.saturating_mul(2).min(self.max_side);
            grew_to = Some(self.side);
        }
    }

    /// Forgets every glyph; the page keeps its side.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.shelves.clear();
    }

    /// Clears the page and places `key` first on it.
    fn start_over(&mut self, key: GlyphKey, width: u32, height: u32) -> Placed {
        self.slots.clear();
        self.shelves.clear();

        match self.find_room(width, height) {
            Some(slot) => {
                self.slots.insert(key, slot);

                Placed::StartedOver(slot)
            }
            None => Placed::TooLarge,
        }
    }

    /// A free rectangle in an existing shelf (best-fit by height, avoiding placing tiny glyphs on
    /// tall shelves while room for a new shelf remains), or in a new one under the last.
    fn find_room(&mut self, width: u32, height: u32) -> Option<Slot> {
        let side = self.side;
        let max_waste_height = height.saturating_mul(2);

        let mut best_tight: Option<(usize, u32)> = None;
        let mut best_any: Option<(usize, u32)> = None;

        for (index, shelf) in self.shelves.iter().enumerate() {
            let fits_height = height <= shelf.height;
            let fits_width = shelf.next_x.checked_add(width).is_some_and(|e| e <= side);

            if fits_height && fits_width {
                if shelf.height <= max_waste_height
                    && best_tight.is_none_or(|(_, best_h)| shelf.height < best_h)
                {
                    best_tight = Some((index, shelf.height));
                }
                if best_any.is_none_or(|(_, best_h)| shelf.height < best_h) {
                    best_any = Some((index, shelf.height));
                }
            }
        }

        let place_in = |shelves: &mut [Shelf], index: usize| {
            let shelf = &mut shelves[index];
            let slot = Slot {
                x: shelf.next_x,
                y: shelf.y,
                width,
                height,
            };

            shelf.next_x = shelf.next_x.saturating_add(width).saturating_add(GAP);

            slot
        };

        if let Some((index, _)) = best_tight {
            return Some(place_in(&mut self.shelves, index));
        }

        let next_y = match self.shelves.last() {
            None => Some(0),
            Some(shelf) => shelf
                .y
                .checked_add(shelf.height)
                .and_then(|y| y.checked_add(GAP)),
        };

        if let Some(next_y) = next_y
            && next_y.checked_add(height).is_some_and(|e| e <= side)
            && width <= side
        {
            self.shelves.push(Shelf {
                y: next_y,
                height,
                next_x: width.saturating_add(GAP),
            });

            return Some(Slot {
                x: 0,
                y: next_y,
                width,
                height,
            });
        }

        // No room for a new shelf: fall back to the tightest taller shelf that still fits.
        best_any.map(|(index, _)| place_in(&mut self.shelves, index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(glyph: u32) -> GlyphKey {
        GlyphKey {
            font: FontId(0),
            glyph,
            kind: FieldKind::Multi,
        }
    }

    fn overlaps(a: Slot, b: Slot) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    #[test]
    fn the_page_starts_at_512_and_glyphs_fit_beside_each_other() {
        let mut packer = AtlasPacker::new();

        let first = packer.place(key(1), 20, 30);
        let second = packer.place(key(2), 25, 28);

        assert_eq!(packer.side(), 512);
        assert_eq!(
            first,
            Placed::Fits(Slot {
                x: 0,
                y: 0,
                width: 20,
                height: 30
            })
        );
        assert_eq!(
            second,
            Placed::Fits(Slot {
                x: 21,
                y: 0,
                width: 25,
                height: 28
            }),
            "one pixel gap"
        );
    }

    #[test]
    fn a_placed_glyph_keeps_its_slot_and_is_found_again() {
        let mut packer = AtlasPacker::new();

        let first = packer.place(key(1), 20, 30);
        let again = packer.place(key(1), 20, 30);

        assert_eq!(first, again);
        assert_eq!(packer.len(), 1);
        assert!(packer.get(&key(1)).is_some());
        assert!(packer.get(&key(2)).is_none());
    }

    #[test]
    fn the_same_glyph_in_another_kind_is_a_different_glyph() {
        let mut packer = AtlasPacker::new();
        let text = key(7);
        let icon = GlyphKey {
            kind: FieldKind::Single,
            ..text
        };

        packer.place(text, 10, 10);
        packer.place(icon, 10, 10);

        assert_eq!(packer.len(), 2);
        assert_ne!(packer.get(&text), packer.get(&icon));
    }

    #[test]
    fn a_full_page_doubles_and_every_glyph_keeps_its_place() {
        let mut packer = AtlasPacker::with_sides(64, 256);
        let mut before = Vec::new();

        // Four 30 pixel glyphs fill a 64 pixel page: two rows of two.
        for glyph in 0..4 {
            packer.place(key(glyph), 30, 30);
            before.push((key(glyph), packer.get(&key(glyph)).unwrap()));
        }

        assert_eq!(packer.side(), 64);

        let placed = packer.place(key(99), 30, 30);

        assert!(matches!(placed, Placed::Grew(128, _)), "{placed:?}");
        assert_eq!(packer.side(), 128);

        for (key, slot) in before {
            assert_eq!(packer.get(&key), Some(slot), "growing must not move glyphs");
        }
    }

    #[test]
    fn growth_stops_at_the_largest_side_and_then_the_page_starts_over() {
        let mut packer = AtlasPacker::with_sides(64, 128);

        let mut last = Placed::TooLarge;

        for glyph in 0..40 {
            last = packer.place(key(glyph), 60, 60);

            if matches!(last, Placed::StartedOver(_)) {
                break;
            }
        }

        assert!(matches!(last, Placed::StartedOver(_)), "{last:?}");
        assert_eq!(packer.side(), 128);
        assert_eq!(packer.len(), 1, "only the glyph that did not fit is left");
    }

    #[test]
    fn try_place_grows_but_leaves_a_full_page_alone() {
        let mut packer = AtlasPacker::with_sides(64, 64);

        packer.place(key(1), 30, 30);
        packer.place(key(2), 30, 30);
        packer.place(key(3), 30, 30);
        packer.place(key(4), 30, 30);

        assert_eq!(packer.try_place(key(5), 30, 30), None);
        assert_eq!(packer.len(), 4, "nothing was cleared");
        assert!(packer.get(&key(1)).is_some());

        packer.clear();

        assert!(packer.is_empty());
        assert_eq!(packer.side(), 64);
        assert!(matches!(
            packer.try_place(key(5), 30, 30),
            Some(Placed::Fits(_))
        ));
    }

    #[test]
    fn a_glyph_larger_than_the_largest_page_cannot_be_placed() {
        let mut packer = AtlasPacker::with_sides(64, 128);

        assert_eq!(packer.place(key(1), 129, 10), Placed::TooLarge);
        assert_eq!(packer.place(key(1), 10, 129), Placed::TooLarge);
        assert!(packer.is_empty());
    }

    #[test]
    fn no_two_glyphs_overlap_and_all_stay_inside_the_page() {
        let mut packer = AtlasPacker::with_sides(128, 128);
        let mut slots = Vec::new();

        for glyph in 0..12 {
            let (width, height) = (10 + glyph % 5 * 7, 12 + glyph % 3 * 9);

            if let Placed::Fits(slot) = packer.place(key(glyph), width, height) {
                slots.push(slot);
            }
        }

        assert!(slots.len() >= 8);

        for (index, slot) in slots.iter().enumerate() {
            assert!(
                slot.x + slot.width <= 128 && slot.y + slot.height <= 128,
                "{slot:?}"
            );

            for other in &slots[index + 1..] {
                assert!(!overlaps(*slot, *other), "{slot:?} overlaps {other:?}");
            }
        }
    }
}
