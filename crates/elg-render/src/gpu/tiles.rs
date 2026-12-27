//! A scroll view's content kept as images of 256 by 256 pixels, so scrolling moves images instead
//! of drawing the content again.

use crate::display::ScrollChanges;
use crate::gpu::retention::{Idle, Retained, age_out_map, idle_of_map, release_from_map};
use crate::gpu::{Limits, Stamp, Target, evict};
use elg_geometry::Rect;
use std::collections::HashMap;

/// The side of a tile, in pixels.
pub const TILE_SIDE: u32 = 256;

/// The longest a tile may sit unused before it is released, in seconds.
const MAX_AGE: f64 = 5.0;

/// How many bytes of tiles the frame being drawn does not need may be kept.
const SPARE_BUDGET: u64 = 64 << 20;

const TILE_BYTES: u64 = (TILE_SIDE as u64) * (TILE_SIDE as u64) * 4;

/// Which tile of which scroll view, at which scale. Tile `(x, y)` covers the content's pixels from
/// `x * 256` and `y * 256`, where a point of the content is `scale` pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub scroll: u64,
    pub x: i32,
    pub y: i32,
    scale: u32,
}

impl TileKey {
    pub fn new(scroll: u64, x: i32, y: i32, scale: f32) -> Self {
        Self {
            scroll,
            x,
            y,
            scale: scale.to_bits(),
        }
    }

    /// Whether `area`, in the content's points, touches this tile. Touching edges do not count.
    pub fn touches(&self, area: Rect, scale: f32) -> bool {
        let side = TILE_SIDE as f32;
        let (left, top) = (self.x as f32 * side, self.y as f32 * side);

        let overlaps = |min: f32, max: f32, tile: f32| {
            (min * scale).floor() < tile + side && tile < (max * scale).ceil()
        };

        overlaps(area.min_x(), area.max_x(), left) && overlaps(area.min_y(), area.max_y(), top)
    }
}

/// A tile of a plan: drawn by one of its passes, or already kept from an earlier frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileUse {
    /// The layer id the plan composites it by.
    pub layer: u32,
    pub key: TileKey,
    /// Whether the plan draws the tile; otherwise it is taken from the cache.
    pub drawn: bool,
    /// Whether the tile is drawn ahead of time, outside what the frame shows, and so is not
    /// composited by it.
    pub ahead: bool,
}

/// Tells the plan builder which tiles are already kept.
pub trait TileLookup {
    /// Whether the tile is kept. Asking counts as using it in the frame being drawn.
    fn is_kept(&mut self, key: TileKey) -> bool;

    /// Whether the tile is kept, without counting as using it.
    fn is_present(&mut self, key: TileKey) -> bool;
}

struct Kept {
    stamp: Stamp,
    /// Holds the texture the group's view looks at.
    image: Target,
    group: wgpu::BindGroup,
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.image.texture.destroy();
    }
}

/// The tiles that are kept, by key.
#[derive(Default)]
pub struct TileCache {
    tiles: HashMap<TileKey, Kept>,
    frame: u64,
    now: f64,
    drawn: u64,
    drawn_ahead: u64,
}

impl TileCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a frame: tiles used from now on count as needed by it.
    pub fn begin_frame(&mut self, frame: u64, now: f64) {
        self.frame = frame;
        self.now = now;
    }

    /// Releases tiles unused for too long, then the least recently used while the tiles the frame
    /// does not need hold more than the budget. Returns how many were released.
    pub fn end_frame(&mut self) -> usize {
        let limits = Limits {
            max_age: MAX_AGE,
            budget: SPARE_BUDGET,
        };

        evict(
            &mut self.tiles,
            |tile| tile.stamp,
            self.frame,
            self.now,
            limits,
        )
    }

    /// The kept tile's image, bound for sampling, counted as used in this frame.
    pub fn take_group(&mut self, key: &TileKey) -> Option<wgpu::BindGroup> {
        let (frame, now) = (self.frame, self.now);
        let tile = self.tiles.get_mut(key)?;

        tile.stamp.touch(frame, now);

        Some(tile.group.clone())
    }

    /// Keeps a tile that was just drawn. One drawn ahead of time is not needed by the frame, so it
    /// counts against the budget for kept images like any tile no frame is using.
    pub fn insert(&mut self, key: TileKey, image: Target, group: wgpu::BindGroup, ahead: bool) {
        let frame = if ahead { 0 } else { self.frame };
        let stamp = Stamp::new(frame, self.now, TILE_BYTES);

        if ahead {
            self.drawn_ahead += 1;
        } else {
            self.drawn += 1;
        }

        self.tiles.insert(
            key,
            Kept {
                stamp,
                image,
                group,
            },
        );
    }

    /// Forgets every tile.
    pub fn release_all(&mut self) {
        self.tiles.clear();
    }

    /// Forgets the tiles whose content changed, and those of scroll views that are gone or that
    /// cannot be told apart.
    pub fn release_changed(&mut self, changes: &ScrollChanges) {
        self.tiles.retain(|key, _| {
            if changes.duplicates.contains(&key.scroll) {
                return false;
            }

            let Some(areas) = changes.changed.get(&key.scroll) else {
                return false;
            };

            // A tile made at another scale may be asked for again, so it is judged at its own.
            let own = f32::from_bits(key.scale);

            !areas.iter().any(|area| key.touches(*area, own))
        });
    }

    /// How many tiles are kept.
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// The bytes the kept tiles hold.
    pub fn bytes(&self) -> u64 {
        self.tiles.values().map(|tile| tile.stamp.bytes).sum()
    }

    /// How many tiles a frame needed and drew since the cache was made.
    pub fn drawn(&self) -> u64 {
        self.drawn
    }

    /// How many tiles were drawn ahead of time since the cache was made.
    pub fn drawn_ahead(&self) -> u64 {
        self.drawn_ahead
    }

    /// Whether the tile is kept; asking does not count as using it.
    pub fn contains(&self, key: &TileKey) -> bool {
        self.tiles.contains_key(key)
    }
}

impl Retained for TileCache {
    fn age_out(&mut self) -> usize {
        age_out_map(
            &mut self.tiles,
            |tile| tile.stamp,
            self.frame,
            self.now,
            MAX_AGE,
        )
    }

    fn idle(&self) -> Vec<Idle> {
        idle_of_map(&self.tiles, |tile| tile.stamp, self.frame)
    }

    fn release(&mut self, ids: &std::collections::HashSet<u64>) {
        release_from_map(&mut self.tiles, ids);
    }
}

impl TileLookup for TileCache {
    fn is_kept(&mut self, key: TileKey) -> bool {
        self.take_group(&key).is_some()
    }

    fn is_present(&mut self, key: TileKey) -> bool {
        self.contains(&key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(x: i32, y: i32) -> TileKey {
        TileKey::new(1, x, y, 1.0)
    }

    #[test]
    fn a_tile_is_touched_by_an_area_overlapping_its_pixels_and_not_by_one_beside_it() {
        let tile = key(0, 1);

        // The tile covers rows 256 to 512 of the content.
        assert!(tile.touches(Rect::new(0.0, 300.0, 10.0, 10.0), 1.0));
        assert!(tile.touches(Rect::new(0.0, 250.0, 10.0, 10.0), 1.0));
        assert!(!tile.touches(Rect::new(0.0, 100.0, 10.0, 156.0), 1.0));
        assert!(!tile.touches(Rect::new(0.0, 512.0, 10.0, 10.0), 1.0));
        assert!(!tile.touches(Rect::new(256.0, 300.0, 10.0, 10.0), 1.0));
    }

    #[test]
    fn the_scale_turns_points_into_the_pixels_a_tile_covers() {
        let tile = TileKey::new(1, 0, 1, 2.0);

        // At 2 pixels a point the tile holds points 128 to 256.
        assert!(tile.touches(Rect::new(0.0, 130.0, 5.0, 5.0), 2.0));
        assert!(!tile.touches(Rect::new(0.0, 100.0, 5.0, 5.0), 2.0));
        assert!(!tile.touches(Rect::new(0.0, 256.0, 5.0, 5.0), 2.0));
    }

    #[test]
    fn keys_differ_by_scroll_place_and_scale() {
        assert_ne!(key(0, 0), key(1, 0));
        assert_ne!(key(0, 0), TileKey::new(2, 0, 0, 1.0));
        assert_ne!(key(0, 0), TileKey::new(1, 0, 0, 1.5));
        assert_eq!(key(3, 4), key(3, 4));
    }
}
