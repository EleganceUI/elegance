//! Which window pixels differ between two frames.

use crate::display::{Item, Scene, items};
use elg_geometry::Rect;

/// A rectangle of window pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    fn edges(self) -> (i64, i64, i64, i64) {
        (
            i64::from(self.x),
            i64::from(self.y),
            i64::from(self.x) + i64::from(self.width),
            i64::from(self.y) + i64::from(self.height),
        )
    }

    fn from_edges(x0: i64, y0: i64, x1: i64, y1: i64) -> Self {
        Self {
            x: x0 as i32,
            y: y0 as i32,
            width: (x1 - x0) as u32,
            height: (y1 - y0) as u32,
        }
    }

    /// Area in pixels.
    pub fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// The smallest rectangle holding both.
    pub fn union(self, other: PixelRect) -> PixelRect {
        let (a, b) = (self.edges(), other.edges());
        Self::from_edges(a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
    }

    /// Whether the two overlap by some area.
    pub fn intersects(self, other: PixelRect) -> bool {
        let (a, b) = (self.edges(), other.edges());
        a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
    }
}

/// The window area a frame must draw, as at most four rectangles of window pixels.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Damage {
    /// The rectangles to redraw. Empty when nothing changed.
    pub rects: Vec<PixelRect>,
}

impl Damage {
    /// Whether no pixel changed, so the frame needs neither drawing nor presenting.
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// The whole window.
    pub fn full(scene: &Scene) -> Self {
        Self::full_in(window_pixels(scene))
    }

    /// The whole window, which is `pixels` wide and high. A window's size in pixels is its own at a
    /// scale that is not whole, not the scene's size times the scale rounded up.
    pub fn full_in(pixels: (u32, u32)) -> Self {
        let (w, h) = pixels;
        if w == 0 || h == 0 {
            Self::default()
        } else {
            Self {
                rects: vec![PixelRect {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                }],
            }
        }
    }

    /// The total number of damaged pixels.
    pub fn area(&self) -> u64 {
        self.rects.iter().map(|r| r.area()).sum()
    }
}

fn window_pixels(scene: &Scene) -> (u32, u32) {
    let px = |points: f32| (points * scene.scale).ceil().clamp(0.0, 1.0e6) as u32;
    (px(scene.size.width), px(scene.size.height))
}

fn to_pixels(rect: Rect, scale: f32, window: (u32, u32)) -> Option<PixelRect> {
    if rect.is_empty() {
        return None;
    }
    let edge =
        |v: f32, round: fn(f32) -> f32, max: u32| round(v * scale).clamp(0.0, max as f32) as i64;
    let (x0, y0) = (
        edge(rect.min_x(), f32::floor, window.0),
        edge(rect.min_y(), f32::floor, window.1),
    );
    let (x1, y1) = (
        edge(rect.max_x(), f32::ceil, window.0),
        edge(rect.max_y(), f32::ceil, window.1),
    );
    (x1 > x0 && y1 > y0).then(|| PixelRect::from_edges(x0, y0, x1, y1))
}

/// How much bigger the bounding box of two rectangles is than the rectangles together.
fn added_area(a: PixelRect, b: PixelRect) -> u64 {
    a.union(b).area().saturating_sub(a.area() + b.area())
}

/// The pair of rectangles that adds the least area when merged.
fn cheapest_pair(rects: &[PixelRect]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, u64)> = None;
    for i in 0..rects.len() {
        for j in i + 1..rects.len() {
            let added = added_area(rects[i], rects[j]);
            if best.is_none_or(|(_, _, least)| added < least) {
                best = Some((i, j, added));
            }
        }
    }
    best.map(|(i, j, _)| (i, j))
}

/// Whether two rectangles merge at no great cost: their bounding box is at most twice the area of the two.
fn cheap_to_merge(a: PixelRect, b: PixelRect) -> bool {
    a.union(b).area() <= 2 * (a.area() + b.area())
}

/// Merges every pair that is cheap to merge, as it finds them, until no pair is left that is. A rectangle that
/// grew is looked at again against the rest. Each pass is quadratic in the rectangles, and a merge leaves one
/// fewer, where looking for the cheapest pair before each merge would be cubic: many small changes next to each
/// other (the rows of a list that moves, the bars of a graph) are hundreds of rectangles.
fn merge_cheap(rects: &mut Vec<PixelRect>) {
    let mut merged_any = true;

    while merged_any {
        merged_any = false;

        let mut i = 0;

        while i < rects.len() {
            let mut j = i + 1;

            while j < rects.len() {
                if cheap_to_merge(rects[i], rects[j]) {
                    rects[i] = rects[i].union(rects[j]);
                    rects.swap_remove(j);
                    merged_any = true;
                    j = i + 1;
                } else {
                    j += 1;
                }
            }

            i += 1;
        }
    }
}

/// How many rectangles that are far apart are merged a pair at a time, the cheapest first; past it they are one
/// rectangle around them all, as so many changes over the window are nearly all of it anyway.
const MOST_MERGED_BY_PAIRS: usize = 64;

/// Merges rectangles. Any pair whose bounding box is at most twice the area of the two merges; then, while more
/// than four are left, the pair that adds the least area merges.
fn merge(mut rects: Vec<PixelRect>) -> Vec<PixelRect> {
    fn merge_pair(rects: &mut Vec<PixelRect>, (i, j): (usize, usize)) {
        let merged = rects[i].union(rects[j]);
        rects.swap_remove(j);
        rects[i] = merged;
    }
    merge_cheap(&mut rects);
    if rects.len() > MOST_MERGED_BY_PAIRS {
        let around = rects.iter().copied().reduce(PixelRect::union);

        return around.into_iter().collect();
    }
    while rects.len() > 4 {
        let Some(pair) = cheapest_pair(&rects) else {
            break;
        };
        merge_pair(&mut rects, pair);
    }
    rects
}

/// The most cells of the sequence-comparison table that are worth filling. Past it, everything
/// between the unchanged ends counts as changed, which only grows the damage.
const MAX_DIFF_CELLS: usize = 4_000_000;

/// The items that were removed from `before` or added in `after`: those outside their longest
/// common subsequence, so an item that kept its place and look is not among them.
pub(crate) fn changed<'a, 'b>(before: &'b [Item<'a>], after: &'b [Item<'a>]) -> Vec<&'b Item<'a>> {
    let mut prefix = 0;
    while prefix < before.len()
        && prefix < after.len()
        && before[prefix].same_drawing(&after[prefix])
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < before.len() - prefix
        && suffix < after.len() - prefix
        && before[before.len() - 1 - suffix].same_drawing(&after[after.len() - 1 - suffix])
    {
        suffix += 1;
    }
    let old = &before[prefix..before.len() - suffix];
    let new = &after[prefix..after.len() - suffix];
    if old.is_empty() || new.is_empty() || old.len().saturating_mul(new.len()) > MAX_DIFF_CELLS {
        return old.iter().chain(new).collect();
    }
    // Longest common subsequence by suffix lengths, so the walk below goes forwards.
    let width = new.len() + 1;
    let mut table = vec![0_u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            table[i * width + j] = if old[i].same_drawing(&new[j]) {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < old.len() && j < new.len() {
        if old[i].same_drawing(&new[j]) {
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            out.push(&old[i]);
            i += 1;
        } else {
            out.push(&new[j]);
            j += 1;
        }
    }
    out.extend(&old[i..]);
    out.extend(&new[j..]);
    out
}

/// The area `new` must redraw to look like a full redraw, given that the window shows `old`.
///
/// It is the whole window when there is no previous frame or the size, scale or background
/// changed. Otherwise it is the area of the commands that were added, removed or changed, in
/// either frame, grown until no backdrop blur or blend mode reads something that changes, and
/// merged into at most four rectangles.
pub fn damage(old: Option<&Scene>, new: &Scene) -> Damage {
    damage_with(old, new, &[])
}

/// Like [`damage`], with `extra` areas (in points) that must be redrawn although no command changed:
/// text whose glyphs were not ready when it was last drawn, for example.
pub fn damage_with(old: Option<&Scene>, new: &Scene, extra: &[Rect]) -> Damage {
    damage_in(old, new, extra, window_pixels(new))
}

/// Like [`damage_with`], for a window that is `pixels` wide and high.
pub fn damage_in(old: Option<&Scene>, new: &Scene, extra: &[Rect], pixels: (u32, u32)) -> Damage {
    elg_core::elg_zone!("damage");

    let Some(old) = old else {
        return Damage::full_in(pixels);
    };
    if old.size != new.size || old.scale != new.scale || old.background != new.background {
        return Damage::full_in(pixels);
    }
    let (before, after) = (items(old), items(new));
    let mut changed: Vec<Rect> = changed(&before, &after)
        .into_iter()
        .map(|item| item.drawn)
        .filter(|r| !r.is_empty())
        .collect();

    changed.extend(extra.iter().copied().filter(|area| !area.is_empty()));

    // Effects that read behind themselves redraw entirely when what they read changes.
    let mut grown = true;
    while grown {
        grown = false;
        for reader in after.iter().filter_map(|item| item.reader) {
            let touched = changed.iter().any(|r| r.intersects(reader.reads));
            let covered = changed
                .iter()
                .any(|r| r.intersection(reader.draws) == reader.draws);
            if touched && !covered {
                changed.push(reader.draws);
                grown = true;
            }
        }
    }
    let window = pixels;
    let rects = changed
        .into_iter()
        .filter_map(|r| to_pixels(r, new.scale, window))
        .collect();
    let damage = Damage {
        rects: merge(rects),
    };

    // Past most of the window, drawing the parts is no cheaper than the whole, and each part is a
    // pass of its own.
    let window_area = u64::from(window.0) * u64::from(window.1);

    if damage.area().saturating_mul(100) >= window_area.saturating_mul(WHOLE_ABOVE_PERCENT) {
        return Damage::full_in(window);
    }

    damage
}

/// The share of the window, in percent, from which damage is the whole window.
const WHOLE_ABOVE_PERCENT: u64 = 70;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::{Command, RectCommand};
    use elg_geometry::{CornerRadii, Size};
    use elg_paint::{BackdropFill, Color, ShapeStyle};

    fn rect(x: f32, y: f32, w: f32, h: f32, color: Color) -> Command {
        Command::Rect(RectCommand {
            rect: Rect::new(x, y, w, h),
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(color),
            border: Color::CLEAR,
            border_width: 0.0,
        })
    }

    fn scene(commands: Vec<Command>) -> Scene {
        Scene {
            size: Size::new(100.0, 100.0),
            scale: 1.0,
            background: Color::BLACK,
            commands,
        }
    }

    fn px(x: i32, y: i32, w: u32, h: u32) -> PixelRect {
        PixelRect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn the_first_frame_and_a_changed_window_redraw_everything() {
        let s = scene(vec![]);
        assert_eq!(damage(None, &s).rects, [px(0, 0, 100, 100)]);
        let bigger = Scene {
            size: Size::new(120.0, 100.0),
            ..s.clone()
        };
        assert_eq!(damage(Some(&s), &bigger).rects, [px(0, 0, 120, 100)]);
        let scaled = Scene {
            scale: 2.0,
            ..s.clone()
        };
        assert_eq!(damage(Some(&s), &scaled).rects, [px(0, 0, 200, 200)]);
        let recoloured = Scene {
            background: Color::WHITE,
            ..s.clone()
        };
        assert!(!damage(Some(&s), &recoloured).is_empty());
    }

    #[test]
    fn an_unchanged_frame_has_no_damage() {
        let s = scene(vec![rect(10.0, 10.0, 20.0, 20.0, Color::WHITE)]);
        assert!(damage(Some(&s), &s.clone()).is_empty());
    }

    #[test]
    fn a_changed_command_damages_its_old_and_new_bounds() {
        let (a, b) = (Color::WHITE, Color::BLACK);
        let old = scene(vec![
            rect(0.0, 0.0, 10.0, 10.0, a),
            rect(50.0, 50.0, 10.0, 10.0, a),
        ]);
        let new = scene(vec![
            rect(0.0, 0.0, 10.0, 10.0, a),
            rect(50.0, 50.0, 10.0, 10.0, b),
        ]);
        assert_eq!(damage(Some(&old), &new).rects, [px(49, 49, 12, 12)]);
        let moved = scene(vec![
            rect(0.0, 0.0, 10.0, 10.0, a),
            rect(70.0, 70.0, 10.0, 10.0, a),
        ]);
        let d = damage(Some(&old), &moved);
        assert!(
            d.rects.len() == 2
                && d.rects.contains(&px(49, 49, 12, 12))
                && d.rects.contains(&px(69, 69, 12, 12))
        );
    }

    #[test]
    fn an_unchanged_command_between_changed_ones_is_left_out_of_the_damage() {
        let (a, b, c) = (Color::WHITE, Color::rgb(0.5, 0.5, 0.5), Color::BLACK);
        let old = scene(vec![
            rect(0.0, 0.0, 10.0, 10.0, a),
            rect(40.0, 40.0, 10.0, 10.0, b),
            rect(90.0, 0.0, 10.0, 10.0, a),
        ]);
        let new = scene(vec![
            rect(0.0, 0.0, 10.0, 10.0, c),
            rect(40.0, 40.0, 10.0, 10.0, b),
            rect(90.0, 0.0, 10.0, 10.0, c),
        ]);
        let d = damage(Some(&old), &new);
        assert_eq!(d.rects.len(), 2, "{d:?}");
        assert!(
            !d.rects.iter().any(|r| r.intersects(px(40, 40, 10, 10))),
            "the middle rectangle did not change: {d:?}"
        );
    }

    #[test]
    fn an_inserted_command_damages_only_itself() {
        let r = |x: f32| rect(x, 0.0, 6.0, 6.0, Color::WHITE);
        let old = scene(vec![r(0.0), r(20.0), r(40.0), r(60.0)]);
        let new = scene(vec![
            r(0.0),
            r(20.0),
            rect(30.0, 30.0, 6.0, 6.0, Color::BLACK),
            r(40.0),
            r(60.0),
        ]);
        assert_eq!(damage(Some(&old), &new).rects, [px(29, 29, 8, 8)]);
    }

    #[test]
    fn damage_over_most_of_the_window_is_the_whole_window_and_a_small_one_is_not() {
        let (old, small, large) = (
            scene(vec![rect(5.0, 5.0, 90.0, 90.0, Color::WHITE)]),
            scene(vec![
                rect(5.0, 5.0, 90.0, 90.0, Color::WHITE),
                rect(10.0, 10.0, 20.0, 20.0, Color::BLACK),
            ]),
            scene(vec![rect(5.0, 5.0, 90.0, 90.0, Color::BLACK)]),
        );

        // 484 of 10000 pixels, with the pixel of edge that is drawn around a shape.
        assert_eq!(damage(Some(&old), &small).rects, [px(9, 9, 22, 22)]);
        // 8100 of 10000: the whole window, in one rectangle.
        assert_eq!(damage(Some(&old), &large).rects, [px(0, 0, 100, 100)]);
    }

    #[test]
    fn a_command_that_changes_its_place_in_painter_order_counts_as_changed() {
        let (a, b) = (
            rect(0.0, 0.0, 10.0, 10.0, Color::WHITE),
            rect(5.0, 5.0, 10.0, 10.0, Color::BLACK),
        );
        let old = scene(vec![a.clone(), b.clone()]);
        let new = scene(vec![b, a]);
        // Swapping two overlapping rectangles changes only the pixels where they overlap. The one
        // that kept its place is unchanged, so the damage is the other's bounds, and it covers them.
        let d = damage(Some(&old), &new);
        assert_eq!(d.rects.len(), 1);
        assert!(d.rects[0].union(px(5, 5, 5, 5)) == d.rects[0], "{d:?}");
        assert!(d.area() < 16 * 16);
    }

    #[test]
    fn a_backdrop_blur_redraws_whole_when_what_it_reads_changes() {
        let blur = Command::Rect(RectCommand {
            rect: Rect::new(40.0, 40.0, 20.0, 20.0),
            radii: CornerRadii::default(),
            fill: ShapeStyle::Backdrop(BackdropFill {
                blur: 10.0,
                ..BackdropFill::default()
            }),
            border: Color::CLEAR,
            border_width: 0.0,
        });
        // The changing rectangle is outside the blurred rectangle but inside the area it reads.
        let old = scene(vec![rect(25.0, 40.0, 5.0, 5.0, Color::WHITE), blur.clone()]);
        let new = scene(vec![rect(25.0, 40.0, 5.0, 5.0, Color::BLACK), blur.clone()]);
        let d = damage(Some(&old), &new);
        let blur_area = px(39, 39, 22, 22);
        assert!(
            d.rects.iter().any(|r| r.union(blur_area) == *r),
            "the blurred rectangle is redrawn: {d:?}"
        );
        // A change far away leaves it alone.
        let far_old = scene(vec![rect(0.0, 0.0, 5.0, 5.0, Color::WHITE), blur.clone()]);
        let far_new = scene(vec![rect(0.0, 0.0, 5.0, 5.0, Color::BLACK), blur]);
        assert_eq!(damage(Some(&far_old), &far_new).rects, [px(0, 0, 6, 6)]);
    }

    #[test]
    fn damage_is_rounded_out_to_whole_pixels_and_limited_to_the_window() {
        let old = Scene {
            scale: 2.0,
            ..scene(vec![rect(95.0, 95.0, 10.0, 10.0, Color::WHITE)])
        };
        let new = Scene {
            scale: 2.0,
            ..scene(vec![])
        };
        assert_eq!(damage(Some(&old), &new).rects, [px(188, 188, 12, 12)]);
        let fractional = Scene {
            scale: 1.5,
            ..scene(vec![rect(10.2, 10.2, 3.0, 3.0, Color::WHITE)])
        };
        let empty = Scene {
            scale: 1.5,
            ..scene(vec![])
        };
        assert_eq!(damage(Some(&fractional), &empty).rects, [px(13, 13, 9, 9)]);
    }

    #[test]
    fn nearby_rectangles_merge_and_there_are_never_more_than_four() {
        let old = scene(
            (0..10)
                .map(|i| rect(i as f32 * 10.0, 0.0, 4.0, 4.0, Color::WHITE))
                .collect(),
        );
        let new = scene(
            (0..10)
                .map(|i| rect(i as f32 * 10.0, 0.0, 4.0, 4.0, Color::BLACK))
                .collect(),
        );
        let d = damage(Some(&old), &new);
        assert!(!d.rects.is_empty() && d.rects.len() <= 4, "{d:?}");
        // Every changed rectangle is still covered.
        for i in 0..10 {
            assert!(d.rects.iter().any(|m| m.intersects(px(i * 10, 0, 4, 4))));
        }
        let two = merge(vec![px(0, 0, 10, 10), px(1000, 1000, 10, 10)]);
        assert_eq!(two.len(), 2, "far apart rectangles stay separate");
        let near = merge(vec![px(0, 0, 10, 10), px(12, 0, 10, 10)]);
        assert_eq!(near, [px(0, 0, 22, 10)]);
    }

    #[test]
    fn hundreds_of_changes_side_by_side_merge_into_the_area_they_cover() {
        // The bars of a graph that moves along at every frame: each is a change of its own, next to the one before.
        let bars: Vec<PixelRect> = (0..600).map(|i| px(10 + i, 20, 1, 40)).collect();
        let merged = merge(bars.clone());

        assert_eq!(merged, [px(10, 20, 600, 40)]);

        // And as many far apart from each other: they are covered, in four rectangles at most.
        let scattered: Vec<PixelRect> = (0..600)
            .map(|i| px(i * 37 % 4000, i * 53 % 3000, 2, 2))
            .collect();
        let merged = merge(scattered.clone());

        assert!(merged.len() <= 4, "{merged:?}");
        for change in scattered {
            assert!(
                merged.iter().any(|m| m.union(change) == *m),
                "{change:?} in {merged:?}"
            );
        }
    }

    #[test]
    fn past_four_rectangles_the_pair_that_adds_the_least_area_merges_first() {
        // No pair here is cheap (bounding box within twice the area), so only the limit of four
        // forces a merge. The two big squares would add 30000 pixels; the two tiny ones add 999.
        let merged = merge(vec![
            px(0, 0, 100, 100),
            px(400, 0, 100, 100),
            px(0, 500, 1, 1),
            px(1000, 500, 1, 1),
            px(5000, 5000, 1, 1),
        ]);
        assert_eq!(merged.len(), 4);
        assert!(merged.contains(&px(0, 500, 1001, 1)), "{merged:?}");
        assert!(merged.contains(&px(0, 0, 100, 100)) && merged.contains(&px(400, 0, 100, 100)));
    }
}

#[cfg(test)]
mod blend_tests {
    use super::*;
    use crate::display::{Command, Layer, RectCommand};
    use elg_geometry::{CornerRadii, Size};
    use elg_paint::{BackdropFill, BlendMode, Color, ShapeStyle};

    fn rect(x: f32, y: f32, w: f32, h: f32, fill: ShapeStyle) -> Command {
        Command::Rect(RectCommand {
            rect: Rect::new(x, y, w, h),
            radii: CornerRadii::default(),
            fill,
            border: Color::CLEAR,
            border_width: 0.0,
        })
    }

    fn scene(blend: BlendMode, shade: Color) -> Scene {
        let glass = rect(
            40.0,
            40.0,
            20.0,
            20.0,
            ShapeStyle::Backdrop(BackdropFill {
                blur: 10.0,
                ..Default::default()
            }),
        );
        let layer = Command::Layer(Box::new(Layer {
            bounds: Rect::new(0.0, 0.0, 100.0, 100.0),
            opacity: 1.0,
            shadow: None,
            inner_shadow: None,
            blur: 0.0,
            blur_opaque: false,
            color_matrix: None,
            blend,
            transform: None,
            mask: None,
            children: vec![glass],
        }));
        Scene {
            size: Size::new(100.0, 100.0),
            scale: 1.0,
            background: Color::WHITE,
            commands: vec![rect(25.0, 40.0, 5.0, 5.0, ShapeStyle::Color(shade)), layer],
        }
    }

    #[test]
    fn a_backdrop_inside_a_blend_layer_still_redraws_when_what_it_reads_changes() {
        for blend in [BlendMode::Normal, BlendMode::Multiply] {
            let d = damage(
                Some(&scene(blend, Color::WHITE)),
                &scene(blend, Color::BLACK),
            );
            // The square at x 25..30 is within the blur's reach of the glass at x 40..60.
            let glass = PixelRect {
                x: 40,
                y: 40,
                width: 20,
                height: 20,
            };
            assert!(
                d.rects.iter().any(|r| r.union(glass) == *r),
                "{blend:?}: the glass is redrawn: {d:?}"
            );
        }
    }
}
