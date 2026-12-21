//! Compiled pipelines kept on disk between runs.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::Color;
use elg_render::display::Scene;
use elg_render::gpu::{GpuContext, GpuOptions, PipelineCacheSettings, Renderer, Target};

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("elg-gpu-pipelines-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    dir
}

fn small_scene() -> Scene {
    scene(
        32,
        32,
        Color::BLACK,
        vec![rect(
            Rect::new(4.0, 4.0, 24.0, 24.0),
            CornerRadii::all(6.0),
            Color::WHITE,
        )],
    )
}

/// A context with a cache in `dir`, or `None` when the adapter cannot have one (only Vulkan can).
fn cached_context(dir: &std::path::Path) -> Option<GpuContext> {
    let mut context = GpuContext::new(GpuOptions::from_env()).ok()?;

    context.enable_pipeline_cache(dir, elg_render::gpu::PIPELINE_CACHE_CAP);

    if context.pipeline_cache().is_none() {
        eprintln!(
            "skipping: {:?} has no pipeline cache",
            context.info().backend
        );

        return None;
    }

    Some(context)
}

#[test]
fn pipelines_made_by_one_run_are_saved_and_read_by_the_next() {
    let dir = temp_dir("two-runs");

    let Some(first) = cached_context(&dir) else {
        return;
    };

    assert_eq!(
        first.pipeline_cache_loaded_bytes(),
        0,
        "nothing on disk yet"
    );

    // Making a pipeline is what makes the cache worth saving; the frame saves it.
    let target = Target::offscreen(&first, 32, 32);
    let mut renderer = Renderer::new();
    renderer.render(&first, &small_scene(), &target);

    let files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();

    assert_eq!(files.len(), 1, "one file for this adapter");

    let file_len = files[0].metadata().unwrap().len();
    assert_eq!(first.errors().count(), 0, "{:?}", first.errors().first());

    let expected = target.read_pixels(&first);
    drop(first);

    // The next run starts from it, and draws the same.
    let Some(second) = cached_context(&dir) else {
        return;
    };

    // What the driver gave is read back whole: the file is that and the header in front of it.
    let loaded = second.pipeline_cache_loaded_bytes() as u64;

    assert!(loaded > 0, "the second run read the first's pipelines");
    assert!(
        loaded < file_len,
        "{loaded} bytes from a {file_len} byte file"
    );

    let again = Target::offscreen(&second, 32, 32);
    Renderer::new().render(&second, &small_scene(), &again);

    assert_eq!(again.read_pixels(&second), expected);
    assert_eq!(second.errors().count(), 0, "{:?}", second.errors().first());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_cache_file_is_ignored_and_replaced() {
    let dir = temp_dir("damaged");

    let Some(first) = cached_context(&dir) else {
        return;
    };
    let target = Target::offscreen(&first, 32, 32);

    Renderer::new().render(&first, &small_scene(), &target);

    let file = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    drop(first);

    // Flip a byte in the middle of the data.
    let mut bytes = std::fs::read(&file).unwrap();
    let middle = bytes.len() / 2;

    bytes[middle] ^= 0xff;
    std::fs::write(&file, &bytes).unwrap();

    let Some(second) = cached_context(&dir) else {
        return;
    };

    assert_eq!(
        second.pipeline_cache_loaded_bytes(),
        0,
        "the damaged data was not used"
    );

    // And everything still draws.
    let again = Target::offscreen(&second, 32, 32);
    Renderer::new().render(&second, &small_scene(), &again);

    assert!(again.read_pixels(&second).chunks(4).any(|p| p[0] == 255));
    assert_eq!(second.errors().count(), 0, "{:?}", second.errors().first());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cache_directory_that_cannot_be_used_does_not_stop_drawing() {
    let dir = temp_dir("blocked");

    // A file where the directory should be.
    std::fs::write(&dir, b"not a directory").unwrap();

    let Some(context) = cached_context(&dir.join("inside")) else {
        let _ = std::fs::remove_file(&dir);

        return;
    };

    let target = Target::offscreen(&context, 32, 32);
    let mut renderer = Renderer::new();
    renderer.render(&context, &small_scene(), &target);

    assert!(target.read_pixels(&context).chunks(4).any(|p| p[0] == 255));
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    // The folder becomes usable. Frames that make no pipeline do not try to save again.
    std::fs::remove_file(&dir).unwrap();
    renderer.render(&context, &small_scene(), &target);

    assert!(!dir.exists(), "no second attempt to write");
    assert!(!context.save_pipeline_cache());
}

#[test]
fn a_context_without_a_cache_makes_no_files_and_saves_nothing() {
    let Some(context) = context() else { return };

    assert!(context.pipeline_cache().is_none());
    assert!(!context.save_pipeline_cache());
}

#[test]
fn settings_put_the_cache_in_their_folder_or_leave_it_out() {
    let dir = temp_dir("settings");

    let Ok(mut moved) = GpuContext::new(GpuOptions::from_env()) else {
        return;
    };

    moved.apply_pipeline_cache_settings(&PipelineCacheSettings::in_folder(&dir));

    if moved.pipeline_cache().is_none() {
        return;
    }

    let target = Target::offscreen(&moved, 32, 32);
    Renderer::new().render(&moved, &small_scene(), &target);

    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

    // Settings that say no cache end one that was on.
    let mut without = GpuContext::new(GpuOptions::from_env()).unwrap();

    without.apply_pipeline_cache_settings(&PipelineCacheSettings::in_folder(&dir));
    without.apply_pipeline_cache_settings(&PipelineCacheSettings::off());

    let target = Target::offscreen(&without, 32, 32);
    Renderer::new().render(&without, &small_scene(), &target);

    assert!(without.pipeline_cache().is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_pipeline_of_the_renderer_is_made_without_an_error() {
    let Some(context) = context() else {
        return;
    };

    elg_render::gpu::make_every_pipeline(&context);

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}
