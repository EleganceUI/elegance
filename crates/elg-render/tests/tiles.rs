//! A scroll view drawn from tiles by a window's renderer: scrolling draws only the tiles that come
//! into view, and every frame equals a full redraw of the same frame.

mod common;

use common::*;
use elg_geometry::{Point, Rect};
use elg_paint::Color;
use elg_render::display::{Command, Scene, Scroll};
use elg_render::gpu::{FrameOutcome, FrameRenderer, GlyphMode, GpuContext};

/// A renderer that redraws everything every frame, to compare against.
fn whole(context: &GpuContext, scene: &Scene) -> Vec<u8> {
    let mut frames = FrameRenderer::new();

    frames.set_full_redraw(true);
    frames.render(context, scene);

    frames.image().unwrap().read_pixels(context)
}

#[test]
fn a_scroll_view_scrolled_draws_only_the_tiles_that_come_into_view() {
    let Some(context) = context() else { return };
    let mut partial = FrameRenderer::new();

    // This counts what each frame needs; tiles drawn ahead have their own tests.
    partial.set_tiles_ahead(0, 0);

    let mut frame = |scrolled: f32, changed: Option<usize>| {
        let scene = scroll_scene(scrolled, changed);

        partial.render(&context, &scene);

        let drawn = partial.image().unwrap().read_pixels(&context);

        assert!(largest_difference(&drawn, &whole(&context, &scene)) <= 1);

        partial.tiles_drawn()
    };

    // Content rows 0 to 200: the first tile.
    assert_eq!(frame(0.0, None), 1);

    // 100 to 300: the second tile comes into view.
    assert_eq!(frame(100.0, None), 2);

    // 50 to 250: the first tile again, as it was kept.
    assert_eq!(frame(50.0, None), 2);

    // A row inside the first tile changes, and only that tile is drawn again.
    assert_eq!(frame(50.0, Some(6)), 3);

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_change_below_the_view_is_there_when_the_content_scrolls_to_it() {
    let Some(context) = context() else { return };
    let mut frames = FrameRenderer::new();

    // The second tile is drawn while it shows, then scrolled away from.
    frames.render(&context, &scroll_scene(100.0, None));
    frames.render(&context, &scroll_scene(0.0, None));

    // Row 14 (content rows 280 to 300) changes while nothing of it is on show.
    let hidden = scroll_scene(0.0, Some(14));

    assert_eq!(frames.render(&context, &hidden), FrameOutcome::NoDamage);

    let scrolled = scroll_scene(100.0, Some(14));

    frames.render(&context, &scrolled);

    let drawn = frames.image().unwrap().read_pixels(&context);

    assert!(largest_difference(&drawn, &whole(&context, &scrolled)) <= 1);

    // The changed row is red where it shows: content row 290 is window row 190.
    let red = Frame {
        pixels: drawn,
        width: SIDE,
    }
    .at(100, 190);

    assert!(red[0] > 200 && red[1] < 60, "{red:?}");
}

#[test]
fn a_scroll_view_that_is_gone_or_replaced_leaves_no_stale_tiles() {
    let Some(context) = context() else { return };
    let mut frames = FrameRenderer::new();

    frames.render(&context, &scroll_scene(0.0, None));

    assert!(!frames.tiles().is_empty());

    // The same id with other content, in another colour.
    let other = scene(SIDE as u32, SIDE as u32, Color::WHITE, vec![]);

    frames.render(&context, &other);

    assert_eq!(frames.tiles().len(), 0, "the scroll view is gone");
}

fn glyph_scene(
    offset: f32,
    fonts: &std::sync::Arc<elg_text::FontLibrary>,
    font: elg_text::FontId,
) -> Scene {
    let word = text(fonts, font, "HELLO", 24.0, (10.0, 100.0), Color::WHITE);

    let scroll = Command::Scroll(Scroll {
        id: 2,
        viewport: Rect::new(10.0, 10.0, 150.0, 60.0),
        offset: Point::new(0.0, offset),
        children: vec![word],
    });

    scene(180, 90, Color::BLACK, vec![scroll])
}

#[test]
fn text_in_a_scroll_view_whose_glyphs_arrive_late_is_drawn_when_it_shows() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);

    let mut frames = FrameRenderer::new();

    frames.set_fonts(fonts.clone());
    frames.set_glyph_mode(GlyphMode::Background);

    // The text is below the view: nothing of it shows, and its glyphs are made meanwhile.
    let hidden = glyph_scene(0.0, &fonts, ids[0]);

    frames.render(&context, &hidden);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);

    while frames.needs_frame() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        frames.render(&context, &hidden);
    }

    // Scrolled into view, it shows as a full redraw with the glyphs would.
    let shown = glyph_scene(60.0, &fonts, ids[0]);

    frames.render(&context, &shown);

    let drawn = frames.image().unwrap().read_pixels(&context);

    let mut reference = FrameRenderer::new();

    reference.set_fonts(fonts.clone());
    reference.set_full_redraw(true);
    reference.render(&context, &shown);

    let expected = reference.image().unwrap().read_pixels(&context);
    let lit = |pixels: &[u8]| pixels.chunks(4).filter(|p| p[0] > 128).count();

    assert!(lit(&expected) > 60, "the reference shows text");
    assert!(largest_difference(&drawn, &expected) <= 1);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn text_in_a_scroll_view_is_redrawn_when_its_glyphs_arrive_after_its_tile_was_drawn() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);

    let mut frames = FrameRenderer::new();

    frames.set_fonts(fonts.clone());
    frames.set_glyph_mode(GlyphMode::Background);

    // The text shows at once, before its glyphs exist: the tile is drawn without it.
    let shown = glyph_scene(60.0, &fonts, ids[0]);

    frames.render(&context, &shown);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);

    while frames.needs_frame() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        frames.render(&context, &shown);
    }

    let drawn = frames.image().unwrap().read_pixels(&context);

    let mut reference = FrameRenderer::new();

    reference.set_fonts(fonts.clone());
    reference.set_full_redraw(true);
    reference.render(&context, &shown);

    let expected = reference.image().unwrap().read_pixels(&context);

    assert!(largest_difference(&drawn, &expected) <= 1);
}

#[test]
fn tiles_made_at_one_scale_are_not_reused_stale_after_the_content_changes_at_another() {
    let Some(context) = context() else { return };
    let mut frames = FrameRenderer::new();

    let at = |scale: f32, changed: Option<usize>| {
        let mut scene = scroll_scene(0.0, changed);

        scene.scale = scale;
        scene.size = elg_geometry::Size::new(SIDE as f32 / scale, SIDE as f32 / scale);

        scene
    };

    frames.render(&context, &at(1.0, None));
    frames.render(&context, &at(2.0, Some(3)));

    // Back at the first scale, with the changed content.
    let last = at(1.0, Some(3));

    frames.render(&context, &last);

    let drawn = frames.image().unwrap().read_pixels(&context);

    assert!(largest_difference(&drawn, &whole(&context, &last)) <= 1);
}

#[test]
fn a_scroll_view_inside_another_follows_its_own_offset_and_content_while_the_outer_tiles_are_kept()
{
    let Some(context) = context() else { return };
    let mut frames = FrameRenderer::new();

    let nested = |inner_offset: f32, changed: Option<usize>| {
        let inner = scroll_scene(inner_offset, changed).commands;
        let outer = Command::Scroll(Scroll {
            id: 9,
            viewport: Rect::new(0.0, 0.0, SIDE as f32, SIDE as f32),
            offset: Point::new(0.0, 0.0),
            children: inner,
        });

        scene(SIDE as u32, SIDE as u32, Color::WHITE, vec![outer])
    };

    frames.render(&context, &nested(0.0, None));

    let before = frames.tiles_drawn();

    for scene in [
        nested(40.0, None),
        nested(40.0, Some(5)),
        nested(0.0, Some(5)),
    ] {
        frames.render(&context, &scene);

        let drawn = frames.image().unwrap().read_pixels(&context);

        assert!(largest_difference(&drawn, &whole(&context, &scene)) <= 1);
    }

    assert!(
        frames.tiles_drawn() > before,
        "the outer tile was drawn again"
    );
}

#[test]
fn text_in_a_scaled_layer_in_a_scroll_view_is_redrawn_in_the_tile_it_lands_in() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);

    // The layer enlarges its text 25 times about the origin, so text drawn in the first tile's
    // rows lands far below them, in other tiles.
    let make = |fonts: &std::sync::Arc<elg_text::FontLibrary>| {
        let word = text(fonts, ids[0], "HI", 12.0, (2.0, 2.0), Color::WHITE);
        let layer = Command::Layer(Box::new(elg_render::display::Layer {
            bounds: Rect::new(0.0, 0.0, 60.0, 30.0),
            opacity: 1.0,
            shadow: None,
            inner_shadow: None,
            blur: 0.0,
            blur_opaque: false,
            color_matrix: None,
            blend: elg_paint::BlendMode::Normal,
            transform: Some(elg_paint::LayerTransform::rotate_scale(
                0.0,
                25.0,
                25.0,
                Point::new(0.0, 0.0),
            )),
            mask: None,
            children: vec![word],
        }));
        let scroll = Command::Scroll(Scroll {
            id: 4,
            viewport: Rect::new(10.0, 10.0, 150.0, 60.0),
            offset: Point::new(0.0, 300.0),
            children: vec![layer],
        });

        scene(180, 90, Color::BLACK, vec![scroll])
    };

    let shown = make(&fonts);
    let mut frames = FrameRenderer::new();

    frames.set_fonts(fonts.clone());
    frames.set_glyph_mode(GlyphMode::Background);
    frames.render(&context, &shown);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);

    while frames.needs_frame() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        frames.render(&context, &shown);
    }

    let drawn = frames.image().unwrap().read_pixels(&context);

    let mut reference = FrameRenderer::new();

    reference.set_fonts(fonts.clone());
    reference.set_full_redraw(true);
    reference.render(&context, &shown);

    let expected = reference.image().unwrap().read_pixels(&context);
    let lit = |pixels: &[u8]| pixels.chunks(4).filter(|p| p[0] > 128).count();

    assert!(lit(&expected) > 200, "the enlarged text shows");
    assert!(largest_difference(&drawn, &expected) <= 1);
}

/// Renders `scene` until a frame has nothing to draw and the frame renderer wants no more frames.
fn settle(frames: &mut FrameRenderer, context: &GpuContext, scene: &Scene) {
    for _ in 0..50 {
        frames.render(context, scene);

        if !frames.needs_frame() {
            return;
        }
    }

    panic!("the frame renderer never settled");
}

#[test]
fn tiles_next_to_what_shows_are_drawn_ahead_in_frames_with_nothing_to_draw() {
    let Some(context) = context() else { return };
    let mut frames = FrameRenderer::new();

    // Only frames with nothing to draw draw tiles ahead.
    frames.set_tiles_ahead(0, 4);
    frames.render(&context, &scroll_scene(0.0, None));

    // The first frame drew what it needed and nothing more.
    assert_eq!(frames.tiles_drawn(), 1);
    assert_eq!(frames.tiles_drawn_ahead(), 0);
    assert!(
        frames.needs_frame(),
        "tiles may be missing next to the view"
    );

    settle(&mut frames, &context, &scroll_scene(0.0, None));

    // The content reaches the next tile down, and no other tile around the view.
    assert_eq!(frames.tiles_drawn_ahead(), 1);
    assert_eq!(frames.tiles().len(), 2);

    // Scrolling to it draws no tile for the frame, and the frame equals a full redraw.
    let scrolled = scroll_scene(100.0, None);

    frames.render(&context, &scrolled);

    assert_eq!(frames.tiles_drawn(), 1, "the tile was there already");

    let drawn = frames.image().unwrap().read_pixels(&context);

    assert!(largest_difference(&drawn, &whole(&context, &scrolled)) <= 1);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_tile_drawn_ahead_shows_a_change_that_was_made_while_it_waited() {
    let Some(context) = context() else { return };
    let mut frames = FrameRenderer::new();

    settle(&mut frames, &context, &scroll_scene(0.0, None));

    assert_eq!(frames.tiles_drawn_ahead(), 1);

    // Row 14 is in the tile below the view, which was drawn ahead: it is drawn again.
    let changed = scroll_scene(0.0, Some(14));

    settle(&mut frames, &context, &changed);

    assert_eq!(frames.tiles_drawn_ahead(), 2);

    let scrolled = scroll_scene(100.0, Some(14));

    frames.render(&context, &scrolled);

    let drawn = frames.image().unwrap().read_pixels(&context);

    assert!(largest_difference(&drawn, &whole(&context, &scrolled)) <= 1);
}

#[test]
fn tiles_drawn_ahead_are_the_idle_images_and_what_the_frame_shows_is_not() {
    let Some(context) = context() else { return };
    let mut frames = FrameRenderer::new();
    let scene = scroll_scene(0.0, None);

    // The frame composited one tile and drew the one below it ahead of time.
    frames.render(&context, &scene);

    assert_eq!(frames.tiles().len(), 2);

    let idle = elg_render::gpu::Retained::idle(frames.tiles());

    assert_eq!(
        idle.len(),
        1,
        "only the tile no frame shows is kept for reuse"
    );
    assert_eq!(idle[0].bytes, 256 * 256 * 4);

    // Frames with nothing to draw do not change that.
    settle(&mut frames, &context, &scene);

    assert_eq!(elg_render::gpu::Retained::idle(frames.tiles()).len(), 1);
}

#[test]
fn scrolling_steadily_finds_the_next_tiles_drawn_without_stopping_to_rest() {
    let Some(context) = context() else { return };
    let mut frames = FrameRenderer::new();

    frames.render(&context, &scroll_scene(0.0, None));

    let needed = frames.tiles_drawn();

    // Every frame scrolls 40 points and has pixels to draw; none is a frame at rest.
    for step in 1..=15 {
        let scene = scroll_scene(40.0 * step as f32, None);

        assert!(matches!(
            frames.render(&context, &scene),
            FrameOutcome::Drawn(_)
        ));

        let drawn = frames.image().unwrap().read_pixels(&context);

        assert!(largest_difference(&drawn, &whole(&context, &scene)) <= 1);
    }

    assert_eq!(
        frames.tiles_drawn(),
        needed,
        "no tile was drawn in a frame that needed it"
    );
    assert!(frames.tiles_drawn_ahead() >= 2);
}
