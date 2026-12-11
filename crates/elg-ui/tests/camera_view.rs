//! The view of a camera: what it draws, how it is mirrored, and that it keeps its camera.

mod common;

use common::Window;
use elg_core::ui_tasks::run_ui_tasks;
use elg_geometry::{ProposedSize, Rect, Size};
use elg_media::{
    Camera, CameraDevice, CameraEngine, CameraOptions, CameraRequest, EngineHost, MediaBackend,
};
use elg_render::display::{Command, ContentMode, PixelFormat};
use elg_ui::{CameraView, IntoView};
use std::sync::{Arc, Mutex};

/// The queue of tasks for the UI thread is the process's: the tests that run it take turns.
static QUEUE: Mutex<()> = Mutex::new(());

/// A camera that captures nothing: the tests push frames to its host.
struct Idle;

impl CameraEngine for Idle {
    fn start(&mut self) {}

    fn stop(&mut self) {}
}

struct Backend;

impl MediaBackend for Backend {
    fn cameras(&self) -> Vec<CameraDevice> {
        Vec::new()
    }

    fn open_camera(
        &self,
        _: &CameraRequest,
        _: EngineHost,
    ) -> Result<Box<dyn CameraEngine>, String> {
        Ok(Box::new(Idle))
    }
}

fn camera(mirrored: bool) -> Camera {
    let backend: Arc<dyn MediaBackend> = Arc::new(Backend);

    Camera::with_backend(
        &backend,
        CameraOptions {
            mirrored,
            ..CameraOptions::default()
        },
    )
}

fn frame_size(window: &Window) -> Size {
    window
        .tree
        .size_that_fits(window.root, ProposedSize::default())
}

#[test]
fn a_camera_view_fills_and_clips_and_is_a_mirror_image_where_the_camera_is() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let window = Window::fill(CameraView::new(&camera(true)).into_view());
    let commands = window.tree.paint(window.root, 1.0).commands;

    // Black first, then the picture, which fills and so is cut off at the view.
    let Command::Clip(clip) = &commands[1] else {
        panic!("{commands:?}");
    };
    let [Command::Video(video)] = &clip.children[..] else {
        panic!("{:?}", clip.children);
    };

    assert_eq!(video.content_mode, Some(ContentMode::Fill));
    assert_eq!(video.uv, Rect::new(1.0, 0.0, -1.0, 1.0));
}

#[test]
fn a_camera_that_is_not_mirrored_shows_the_picture_as_it_is_and_fit_does_not_clip() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let view = CameraView::new(&camera(false)).mode(ContentMode::Fit);
    let window = Window::fill(view.into_view());
    let commands = window.tree.paint(window.root, 1.0).commands;
    let Command::Video(video) = &commands[1] else {
        panic!("{commands:?}");
    };

    assert_eq!(video.content_mode, Some(ContentMode::Fit));
    assert_eq!(video.uv, Rect::new(0.0, 0.0, 1.0, 1.0));
}

#[test]
fn the_view_is_320_by_180_until_the_first_frame_and_then_the_size_of_the_frames() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let camera = camera(true);
    let mut window = Window::fill(CameraView::new(&camera).into_view());

    assert_eq!(frame_size(&window), Size::new(320.0, 180.0));

    camera
        .feed()
        .push(PixelFormat::Bgra, 64, 48, vec![0; 64 * 48 * 4], false);
    run_ui_tasks();
    window.frame();

    assert_eq!(frame_size(&window), Size::new(64.0, 48.0));
    assert_eq!(camera.size(), Size::new(64.0, 48.0));
}

#[test]
fn a_view_keeps_its_camera_when_the_app_lets_go_of_it() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let camera = camera(true);
    let feed = camera.feed().sender();
    let mut window = Window::fill(CameraView::new(&camera).into_view());

    drop(camera);
    feed.push(PixelFormat::Bgra, 32, 24, vec![0; 32 * 24 * 4], false);
    run_ui_tasks();
    window.frame();

    assert_eq!(frame_size(&window), Size::new(32.0, 24.0));
}
