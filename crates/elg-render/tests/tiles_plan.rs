//! Planning a scroll view's content as tiles.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Point, Rect, Size};
use elg_paint::{BackdropFill, Color, ShapeStyle};
use elg_render::display::{Command, Scene, Scroll};
use elg_render::gpu::{Effects, TILE_SIDE, TileKey, TileLookup, TileOptions, build_plan_tiled};
use std::collections::HashSet;

struct Kept(bool);

impl TileLookup for Kept {
    fn is_kept(&mut self, _key: TileKey) -> bool {
        self.0
    }

    fn is_present(&mut self, _key: TileKey) -> bool {
        self.0
    }
}

fn planned(scene: &Scene, kept: bool, region: Option<Rect>) -> elg_render::gpu::Plan {
    let mut lookup = Kept(kept);
    let direct = HashSet::new();
    let options = TileOptions {
        lookup: &mut lookup,
        direct: &direct,
    };

    build_plan_tiled(
        scene,
        Effects::Full,
        &Default::default(),
        region,
        Some(options),
    )
}

fn tall_scroll(content: Vec<Command>) -> Scene {
    let scroll = Command::Scroll(Scroll {
        id: 5,
        viewport: Rect::new(0.0, 0.0, 100.0, 150.0),
        offset: Point::new(0.0, 300.0),
        children: content,
    });

    Scene {
        size: Size::new(100.0, 150.0),
        scale: 2.0,
        background: Color::WHITE,
        commands: vec![scroll],
    }
}

fn plain_row() -> Command {
    rect(
        Rect::new(0.0, 320.0, 100.0, 20.0),
        CornerRadii::default(),
        Color::BLACK,
    )
}

#[test]
fn a_scroll_views_content_is_drawn_from_tiles_under_what_shows_of_it() {
    let scene = tall_scroll(vec![plain_row()]);
    let plan = planned(&scene, false, None);

    // Content pixels 600 to 900 show: the tiles from 512 and from 768.
    let rows: Vec<i32> = plan.tiles.iter().map(|tile| tile.key.y).collect();

    assert_eq!(rows, vec![2, 3]);
    assert!(plan.tiles.iter().all(|tile| tile.drawn));

    // Two tile passes and the window's.
    assert_eq!(plan.passes.len(), 3);
    assert!(
        plan.passes[..2]
            .iter()
            .all(|pass| pass.size == (TILE_SIDE, TILE_SIDE))
    );

    // Tiles that are kept are composited and not drawn again.
    let kept = planned(&scene, true, None);

    assert_eq!(kept.passes.len(), 1);
    assert_eq!(kept.tiles.len(), 2);
    assert!(kept.tiles.iter().all(|tile| !tile.drawn));
}

#[test]
fn only_the_tiles_under_the_part_being_drawn_are_planned() {
    let scene = tall_scroll(vec![plain_row()]);

    // The top 100 window pixels show content pixels 600 to 700: the first of the two tiles.
    let top = Rect::new(0.0, 0.0, 200.0, 100.0);
    let plan = planned(&scene, false, Some(top));

    assert_eq!(plan.tiles.len(), 1);
    assert_eq!(plan.tiles[0].key.y, 2);
}

#[test]
fn content_that_reads_what_is_behind_it_is_drawn_directly() {
    let backdrop = rect(
        Rect::new(0.0, 320.0, 100.0, 20.0),
        CornerRadii::default(),
        ShapeStyle::Backdrop(BackdropFill {
            blur: 4.0,
            ..Default::default()
        }),
    );
    let plan = planned(&tall_scroll(vec![backdrop]), false, None);

    assert!(plan.tiles.is_empty());
    assert_eq!(plan.passes.len(), 1);
}

#[test]
fn scroll_views_sharing_an_id_and_fractional_placements_are_drawn_directly() {
    let scene = tall_scroll(vec![plain_row()]);
    let mut lookup = Kept(false);
    let direct: HashSet<u64> = [5].into_iter().collect();
    let plan = build_plan_tiled(
        &scene,
        Effects::Full,
        &Default::default(),
        None,
        Some(TileOptions {
            lookup: &mut lookup,
            direct: &direct,
        }),
    );

    assert!(plan.tiles.is_empty());

    // Not at all: no tiles without being asked.
    let plain = build_plan_tiled(&scene, Effects::Full, &Default::default(), None, None);

    assert!(plain.tiles.is_empty());
}

#[test]
fn drawn_from_tiles_or_directly_the_frame_differs_by_the_rounding_of_a_tile() {
    let Some(context) = context() else { return };

    for scale in [1.0_f32, 1.5, 2.0] {
        let mut scene = scroll_scene(37.0, Some(5));

        scene.scale = scale;
        scene.size = Size::new(SIDE as f32 / scale, SIDE as f32 / scale);

        let pixels = |direct: bool| {
            let mut renderer = elg_render::gpu::Renderer::new();
            let target = elg_render::gpu::Target::offscreen(&context, SIDE as u32, SIDE as u32);

            renderer.draw_scrolls_directly(direct);
            renderer.render(&context, &scene, &target);
            target.read_pixels(&context)
        };

        let difference = largest_difference(&pixels(false), &pixels(true));

        // A tile holds 8-bit colour, so its anti-aliased edges are rounded once more than a
        // direct draw's. A frame drawn in part and the same frame drawn whole both use tiles, and
        // are compared above to within 1.
        assert!(difference <= 2, "scale {scale}: {difference}");
    }
}

#[derive(Debug)]
struct NoFrames;

impl elg_render::display::FrameSource for NoFrames {
    fn id(&self) -> u64 {
        1
    }

    fn version(&self) -> u64 {
        0
    }
}

fn video() -> Command {
    Command::Video(elg_render::display::VideoCommand {
        rect: Rect::new(0.0, 320.0, 100.0, 20.0),
        uv: Rect::new(0.0, 0.0, 1.0, 1.0),
        source: std::sync::Arc::new(NoFrames),
        frame_version: 0,
        opacity: 1.0,
        content_mode: None,
    })
}

#[test]
fn what_cannot_be_drawn_is_counted_once_however_many_tiles_draw_it() {
    let scene = tall_scroll(vec![video()]);
    let count = |plan: &elg_render::gpu::Plan| -> usize {
        plan.passes.iter().map(|pass| pass.batch.unsupported).sum()
    };

    assert_eq!(planned(&scene, false, None).tiles.len(), 2);
    assert_eq!(count(&planned(&scene, false, None)), 1);

    // The same scroll view drawn directly.
    let direct = build_plan_tiled(&scene, Effects::Full, &Default::default(), None, None);

    assert_eq!(count(&direct), 1);
}

#[test]
fn a_scroll_view_absurdly_far_from_the_window_is_drawn_directly_without_overflow() {
    let mut scene = tall_scroll(vec![plain_row()]);

    for offset in [1.0e12_f32, -1.0e12, f32::MAX, f32::NAN, f32::INFINITY] {
        if let Command::Scroll(scroll) = &mut scene.commands[0] {
            scroll.offset = Point::new(offset, offset);
        }

        let plan = planned(&scene, false, None);

        assert!(plan.tiles.is_empty(), "offset {offset}");
    }
}

fn planned_ahead(scene: &Scene, present: bool, most: usize) -> elg_render::gpu::Plan {
    let mut lookup = Kept(present);
    let direct = HashSet::new();
    let options = TileOptions {
        lookup: &mut lookup,
        direct: &direct,
    };

    elg_render::gpu::build_plan_ahead(
        scene,
        Effects::Full,
        &Default::default(),
        options,
        most,
        None,
        None,
    )
}

/// A scroll view of 700 points by 80, scrolled so its first tile row and column show.
fn wide_scroll() -> Scene {
    let rows = (0..40)
        .map(|row| {
            rect(
                Rect::new(0.0, 20.0 * row as f32, 700.0, 16.0),
                CornerRadii::default(),
                Color::BLACK,
            )
        })
        .collect();
    let scroll = Command::Scroll(Scroll {
        id: 8,
        viewport: Rect::new(0.0, 0.0, 100.0, 100.0),
        offset: Point::new(0.0, 0.0),
        children: rows,
    });

    scene(100, 100, Color::WHITE, vec![scroll])
}

#[test]
fn the_plan_for_tiles_ahead_draws_only_tiles_and_only_those_outside_the_view() {
    let plan = planned_ahead(&wide_scroll(), false, 100);

    // The view shows tile (0, 0). The content, 700 by 800, reaches the tiles to the right and
    // below it, and nothing is left of or above it.
    let mut places: Vec<(i32, i32)> = plan.tiles.iter().map(|t| (t.key.x, t.key.y)).collect();

    places.sort_unstable();

    assert_eq!(places, vec![(0, 1), (1, 0), (1, 1)]);
    assert!(plan.tiles.iter().all(|tile| tile.drawn && tile.ahead));

    // Nothing of the window is drawn: every pass is a layer, and the tiles' own.
    assert!(plan.passes.iter().all(|pass| pass.layer.is_some()));
    assert_eq!(plan.passes.len(), 3);
}

#[test]
fn the_plan_for_tiles_ahead_stops_at_the_most_asked_for_and_skips_tiles_already_kept() {
    let plan = planned_ahead(&wide_scroll(), false, 2);

    assert_eq!(plan.tiles.len(), 2);
    assert_eq!(plan.passes.len(), 2);

    let kept = planned_ahead(&wide_scroll(), true, 100);

    assert!(kept.tiles.is_empty());
    assert!(kept.passes.is_empty());
}
