//! Glyph fields made in the background, and kept on disk between runs.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Rect, Size};
use elg_paint::Color;
use elg_render::display::{Command, Scene};
use elg_render::gpu::{
    FrameOutcome, FrameRenderer, GlyphAtlas, GlyphMode, Renderer, SharedAtlas, Target,
};
use elg_text::GlyphCache;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn scene_with_text(fonts: &elg_text::FontLibrary, font: elg_text::FontId) -> Scene {
    let commands = vec![
        text(fonts, font, "Late", 32.0, (6.0, 4.0), Color::WHITE),
        rect(
            Rect::new(150.0, 60.0, 20.0, 20.0),
            CornerRadii::default(),
            Color::rgb(0.0, 0.0, 1.0),
        ),
    ];

    Scene {
        size: Size::new(180.0, 90.0),
        scale: 1.0,
        background: Color::BLACK,
        commands,
    }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("elg-gpu-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    dir
}

#[test]
fn text_whose_glyphs_are_not_ready_appears_in_a_later_frame_which_draws_only_it() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);
    let scene = scene_with_text(&fonts, ids[0]);

    // What a frame that waited for its glyphs looks like.
    let reference = Target::offscreen(&context, 180, 90);
    let mut waiting = Renderer::new();
    waiting.set_fonts(fonts.clone());
    waiting.render(&context, &scene, &reference);
    let expected = reference.read_pixels(&context);

    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();

    let mut frames = FrameRenderer::new();
    frames.set_fonts(fonts.clone());
    frames.set_glyph_mode(GlyphMode::Background);
    frames.set_glyph_waker(Some(Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    })));

    // The first frame draws the rectangle and no text.
    assert!(matches!(
        frames.render(&context, &scene),
        FrameOutcome::Drawn(_)
    ));

    let before = frames.image().unwrap().read_pixels(&context);
    let text_pixels = |pixels: &[u8]| {
        pixels
            .chunks(4)
            .filter(|p| p[0] > 200 && p[2] > 200)
            .count()
    };

    assert!(frames.needs_frame(), "fields are still being made");
    assert_ne!(before, expected);

    // Frames follow until the glyphs have arrived.
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut drawn_for_text = None;

    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));

        if let FrameOutcome::Drawn(damage) = frames.render(&context, &scene) {
            drawn_for_text = Some(damage);

            if !frames.needs_frame() {
                break;
            }
        }
    }

    let damage = drawn_for_text.expect("the glyphs arrived and a frame was drawn for them");

    // Only the text's own area was drawn, not the window.
    assert!(damage.area() < 180 * 90 / 2, "{damage:?}");
    assert!(
        !damage.rects.iter().any(|r| r.x as f32 > 140.0),
        "the rectangle was not redrawn: {damage:?}"
    );

    let after = frames.image().unwrap().read_pixels(&context);

    assert_eq!(after, expected, "and it is what a waiting frame draws");
    assert!(wakes.load(Ordering::Relaxed) >= 1, "the waker was told");
    // Some fields may be made between the frame's two polls, so the first frame can show part of
    // the text; it never shows all of it.
    assert!(text_pixels(&before) < text_pixels(&after));
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    // Nothing more to draw once everything has arrived.
    assert_eq!(frames.render(&context, &scene), FrameOutcome::NoDamage);
}

#[test]
fn a_frame_that_asks_for_new_glyphs_waits_a_moment_for_them_and_is_drawn_whole() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);
    let scene = scene_with_text(&fonts, ids[0]);

    // What a frame that waited for all of its glyphs looks like.
    let reference = Target::offscreen(&context, 180, 90);
    let mut waiting = Renderer::new();
    waiting.set_fonts(fonts.clone());
    waiting.render(&context, &scene, &reference);
    let expected = reference.read_pixels(&context);

    let mut frames = FrameRenderer::new();
    frames.set_fonts(fonts);
    frames.set_glyph_mode(GlyphMode::Held(Duration::from_secs(5)));

    // The first frame has the text in it: the glyphs were waited for, and nothing is drawn later.
    assert!(matches!(
        frames.render(&context, &scene),
        FrameOutcome::Drawn(_)
    ));
    assert_eq!(frames.image().unwrap().read_pixels(&context), expected);
    assert!(!frames.needs_frame(), "no glyph is still on its way");
    assert_eq!(frames.render(&context, &scene), FrameOutcome::NoDamage);
}

#[test]
fn what_reaches_the_atlas_is_told_to_each_window_that_draws_from_it_on_its_own() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);
    let scene = scene_with_text(&fonts, ids[0]);

    let mut atlas = GlyphAtlas::new(&context, fonts, None, None, GlyphMode::Blocking);
    let (first, second) = (atlas.subscribe(), atlas.subscribe());

    // The first one's frame waits for the fields, so it draws with them, and none is owed to it.
    atlas.prepare(&context, &scene, first);

    assert!(!atlas.has_arrived(first));

    // The second has not looked since: the text of its windows that was drawn before is drawn again.
    assert!(atlas.has_arrived(second));

    let told = atlas.take_arrived(second);

    assert!(told.len() >= 4, "{} glyphs were told", told.len());
    assert!(!atlas.has_arrived(second));
    assert!(!atlas.has_arrived(first), "taking is for one window only");
}

#[test]
fn an_atlas_that_starts_over_for_one_window_still_owes_the_others_what_it_told_them_of() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);

    // A page that holds about a dozen glyphs: eight letters fit, and eight others do not fit beside them.
    let mut atlas = GlyphAtlas::new(&context, fonts.clone(), None, None, GlyphMode::Blocking);

    atlas.limit_page(&context, 128, 128);

    let scene_of = |letters: &str| {
        let run = text(&fonts, ids[0], letters, 20.0, (2.0, 2.0), Color::WHITE);

        (
            Scene {
                size: Size::new(400.0, 40.0),
                scale: 1.0,
                background: Color::BLACK,
                commands: vec![run.clone()],
            },
            run,
        )
    };
    let (early, early_run) = scene_of("ABCDEFGH");
    let (later, _) = scene_of("IJKLMNOP");

    let Command::Glyphs(run) = early_run else {
        panic!("text is a run of glyphs");
    };
    let first_letter = elg_render::gpu::glyph_key(run.font, run.glyphs[0].glyph, run.kind);

    let (first, second) = (atlas.subscribe(), atlas.subscribe());

    // The first one draws the early letters, which are on the page. The second has not looked at them yet.
    atlas.prepare(&context, &early, first);

    assert!(atlas.placement(&first_letter).is_some());
    assert!(atlas.has_arrived(second));

    // The first one goes on to letters that do not fit beside those: the page starts over, and the early
    // letters are not on it now.
    atlas.prepare(&context, &later, first);

    assert!(
        atlas.placement(&first_letter).is_none(),
        "the page started over"
    );

    // The second was told that the early letters had arrived and has not drawn them: it still is owed that,
    // or its text that waited for them would never be drawn. (It is told of the new letters as well.)
    let owed = atlas.take_arrived(second);

    assert!(
        owed.contains(&first_letter),
        "the second forgot the early letters: {} glyphs are owed",
        owed.len()
    );
}

#[test]
fn text_that_waited_for_its_glyphs_is_drawn_again_by_every_renderer_that_shares_the_atlas() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);
    let scene = scene_with_text(&fonts, ids[0]);

    // What a frame that waited for its glyphs looks like.
    let reference = Target::offscreen(&context, 180, 90);
    let mut waiting = Renderer::new();
    waiting.set_fonts(fonts.clone());
    waiting.render(&context, &scene, &reference);
    let expected = reference.read_pixels(&context);

    let atlas = SharedAtlas::default();

    atlas.set_fonts(fonts);
    atlas.set_mode(GlyphMode::Background);

    let mut first = FrameRenderer::new();
    let mut second = FrameRenderer::new();

    first.share_glyph_atlas(&atlas);
    second.share_glyph_atlas(&atlas);

    // The first one draws without the glyphs, which are being made, once for both of them.
    first.render(&context, &scene);

    assert_ne!(first.image().unwrap().read_pixels(&context), expected);

    // It looks again and again, and finds them: they are put on the page, and it takes them.
    let deadline = Instant::now() + Duration::from_secs(20);

    while first.image().unwrap().read_pixels(&context) != expected && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
        first.render(&context, &scene);
    }

    assert_eq!(first.image().unwrap().read_pixels(&context), expected);

    // What the first took is not taken from the second: it is told of the glyphs on its own, whatever it has
    // drawn, and is owed a frame for them.
    assert!(second.needs_frame(), "the second is owed a frame for them");
    assert!(matches!(
        second.render(&context, &scene),
        FrameOutcome::Drawn(_)
    ));
    assert_eq!(second.image().unwrap().read_pixels(&context), expected);

    let (made, loaded) = atlas.made_and_loaded();

    assert!(made >= 4 && loaded == 0, "{made} made, {loaded} loaded");
}

#[test]
fn a_second_run_reads_the_fields_from_the_disk_cache() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);
    let scene = scene_with_text(&fonts, ids[0]);

    let dir = temp_dir("second-run");

    let target = Target::offscreen(&context, 180, 90);

    let mut first = Renderer::new();
    first.set_fonts(fonts.clone());
    first.set_glyph_cache(Some(GlyphCache::new(&dir)));
    first.render(&context, &scene, &target);

    let (made, loaded) = first.atlas().unwrap().made_and_loaded();
    let expected = target.read_pixels(&context);

    assert!(
        made >= 4 && loaded == 0,
        "the first run makes them: {made} made, {loaded} loaded"
    );

    let again = Target::offscreen(&context, 180, 90);

    let mut second = Renderer::new();
    second.set_fonts(fonts.clone());
    second.set_glyph_cache(Some(GlyphCache::new(&dir)));
    second.render(&context, &scene, &again);

    let (made, loaded) = second.atlas().unwrap().made_and_loaded();

    assert_eq!(made, 0, "nothing is made again");
    assert!(loaded >= 4);
    assert_eq!(again.read_pixels(&context), expected);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn after_a_lost_device_the_atlas_is_filled_again_from_the_cache() {
    let Some(mut context) = context() else { return };
    let (fonts, ids) = fonts(1);
    let scene = scene_with_text(&fonts, ids[0]);

    let dir = temp_dir("refill");

    let mut frames = FrameRenderer::new();
    frames.set_fonts(fonts);
    frames.set_glyph_cache(Some(GlyphCache::new(&dir)));
    frames.render(&context, &scene);

    let before = frames.image().unwrap().read_pixels(&context);

    context.lose_device();
    assert!(context.recover().unwrap());

    assert!(matches!(
        frames.render(&context, &scene),
        FrameOutcome::Drawn(_)
    ));

    let (made, loaded) = frames.renderer().atlas().unwrap().made_and_loaded();

    assert_eq!(made, 0, "the new atlas was filled without making anything");
    assert!(loaded >= 4);
    assert_eq!(frames.image().unwrap().read_pixels(&context), before);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn text_that_masks_a_layer_shows_the_content_when_its_glyphs_have_arrived() {
    let Some(context) = context() else { return };
    let (fonts, ids) = fonts(1);
    let mut masked = elg_render::display::Layer {
        mask: Some(vec![text(
            &fonts,
            ids[0],
            "Late",
            48.0,
            (6.0, 4.0),
            Color::WHITE,
        )]),
        ..match layer(Rect::new(0.0, 0.0, 180.0, 90.0), 1.0, Vec::new()) {
            Command::Layer(layer) => *layer,
            _ => unreachable!(),
        }
    };

    masked.children = vec![rect(
        Rect::new(0.0, 0.0, 180.0, 90.0),
        CornerRadii::default(),
        Color::rgb(1.0, 0.0, 0.0),
    )];

    let scene = Scene {
        size: Size::new(180.0, 90.0),
        scale: 1.0,
        background: Color::BLACK,
        commands: vec![Command::Layer(Box::new(masked))],
    };

    // What a frame that waited for its glyphs looks like.
    let reference = Target::offscreen(&context, 180, 90);
    let mut waiting = Renderer::new();
    waiting.set_fonts(fonts.clone());
    waiting.render(&context, &scene, &reference);
    let expected = reference.read_pixels(&context);
    let red = |pixels: &[u8]| pixels.chunks(4).filter(|p| p[0] > 200 && p[1] < 60).count();

    assert!(
        red(&expected) > 200,
        "the waiting frame shows the content through the glyphs"
    );

    let mut frames = FrameRenderer::new();
    frames.set_fonts(fonts.clone());
    frames.set_glyph_mode(GlyphMode::Background);

    frames.render(&context, &scene);

    let deadline = Instant::now() + Duration::from_secs(20);

    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
        frames.render(&context, &scene);

        if !frames.needs_frame() {
            break;
        }
    }

    let after = frames.image().unwrap().read_pixels(&context);

    assert_eq!(
        after, expected,
        "the masked layer is drawn again when the glyphs arrive"
    );
}
