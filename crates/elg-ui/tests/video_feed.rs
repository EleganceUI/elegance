//! Frames pushed by the app, and the view that shows them. Ported from the C++ tests of video
//! views and feeds.

mod common;

use common::Window;
use elg_core::ui_tasks::run_ui_tasks;
use elg_geometry::{Rect, Size};
use elg_render::display::{Command, ContentMode, PixelFormat};
use elg_ui::{IntoView, VideoFeed, VideoFeedView};
use std::sync::Mutex;

/// The queue of tasks for the UI thread is the process's: the tests that run it take turns.
static QUEUE: Mutex<()> = Mutex::new(());

fn bgra(width: u32, height: u32) -> Vec<u8> {
    vec![200; (width * height * 4) as usize]
}

#[test]
fn a_feed_has_no_size_and_no_frame_until_the_first_is_pushed_and_has_none_after_a_clear() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let feed = VideoFeed::new();

    assert_eq!(feed.size(), Size::default());
    assert!(!feed.has_frame());

    // Pushed from another thread, as a decoder or a camera does; the state is the UI thread's.
    let sender = feed.sender();

    std::thread::spawn(move || sender.push(PixelFormat::Bgra, 64, 32, bgra(64, 32), false))
        .join()
        .unwrap();
    run_ui_tasks();

    assert_eq!(feed.size(), Size::new(64.0, 32.0));
    assert!(feed.has_frame());

    feed.clear();
    run_ui_tasks();

    assert_eq!(feed.size(), Size::default());
    assert!(!feed.has_frame());
}

#[test]
fn a_frame_with_no_area_or_too_few_bytes_is_ignored() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let feed = VideoFeed::new();

    feed.push(PixelFormat::Bgra, 0, 10, Vec::new(), false);
    feed.push(PixelFormat::Bgra, 10, 0, Vec::new(), false);
    feed.push(PixelFormat::Bgra, 10, 10, vec![0; 399], false);
    feed.push(PixelFormat::Nv12, 10, 10, vec![0; 100], false);
    run_ui_tasks();

    assert!(!feed.has_frame());

    // An NV12 picture of 10 by 10 is 100 bytes of luma and 50 of chroma.
    feed.push(PixelFormat::Nv12, 10, 10, vec![0; 150], true);
    run_ui_tasks();

    assert_eq!(feed.size(), Size::new(10.0, 10.0));
}

#[test]
fn a_view_of_a_feed_is_black_with_the_picture_on_it_and_clips_it_where_it_fills() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let feed = VideoFeed::new();
    let fit = Window::sized(VideoFeedView::new(&feed).into_view(), 200.0, 100.0);
    let fill = Window::sized(
        VideoFeedView::new(&feed)
            .mode(ContentMode::Fill)
            .mirrored(true)
            .into_view(),
        200.0,
        100.0,
    );
    let commands = |window: &Window| window.tree.paint(window.root, 1.0).commands;
    let fit = commands(&fit);
    let fill = commands(&fill);

    // Black over the frame, then the picture.
    assert_eq!(fit.len(), 2, "{fit:?}");
    assert!(
        matches!(&fit[0], Command::Rect(rect) if rect.rect == Rect::new(0.0, 0.0, 200.0, 100.0))
    );

    let Command::Video(video) = &fit[1] else {
        panic!("{:?}", fit[1]);
    };

    assert_eq!(video.rect, Rect::new(0.0, 0.0, 200.0, 100.0));
    assert_eq!(video.uv, Rect::new(0.0, 0.0, 1.0, 1.0));
    assert_eq!(video.content_mode, Some(ContentMode::Fit));
    assert_eq!(video.opacity, 1.0);

    // The picture that fills is cut off at the frame, and read from the right when mirrored.
    assert_eq!(fill.len(), 2, "{fill:?}");

    let Command::Clip(clip) = &fill[1] else {
        panic!("{:?}", fill[1]);
    };
    let [Command::Video(video)] = &clip.children[..] else {
        panic!("{:?}", clip.children);
    };

    assert_eq!(clip.rect, Rect::new(0.0, 0.0, 200.0, 100.0));
    assert_eq!(video.uv, Rect::new(1.0, 0.0, -1.0, 1.0));
    assert_eq!(video.content_mode, Some(ContentMode::Fill));
}

#[test]
fn a_view_is_320_by_180_until_there_is_a_picture_and_then_the_size_of_it() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let feed = VideoFeed::new();
    let mut window = Window::fill(VideoFeedView::new(&feed).into_view());
    let size = |window: &Window| {
        window
            .tree
            .size_that_fits(window.root, elg_geometry::ProposedSize::default())
    };

    assert_eq!(size(&window), Size::new(320.0, 180.0));

    feed.push(PixelFormat::Bgra, 64, 48, bgra(64, 48), false);
    run_ui_tasks();
    window.frame();

    assert_eq!(size(&window), Size::new(64.0, 48.0));
}

#[test]
fn a_new_frame_is_a_new_version_of_the_source_and_wakes_who_asked() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let feed = VideoFeed::new();
    let window = Window::fill(VideoFeedView::new(&feed).into_view());
    let commands = window.tree.paint(window.root, 1.0).commands;
    let Command::Video(video) = &commands[1] else {
        panic!("{commands:?}");
    };
    let source = video.source.clone();
    let woken = Arc::new(AtomicUsize::new(0));
    let counted = woken.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    });

    source.watch(&wake);

    let before = source.version();

    feed.push(PixelFormat::Bgra, 8, 8, bgra(8, 8), false);
    feed.push(PixelFormat::Bgra, 8, 8, bgra(8, 8), false);

    assert!(source.version() > before);
    assert_eq!(woken.load(Ordering::Relaxed), 2);
    assert!(source.frame().is_some());

    // What asked has gone: nothing is called.
    drop(wake);
    feed.clear();

    assert_eq!(woken.load(Ordering::Relaxed), 2);
    assert!(source.frame().is_none());
}

#[test]
fn a_view_keeps_working_when_the_app_lets_go_of_the_feed_it_shows() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let feed = VideoFeed::new();
    let sender = feed.sender();
    let mut window = Window::fill(VideoFeedView::new(&feed).into_view());

    drop(feed);
    sender.push(PixelFormat::Bgra, 64, 48, bgra(64, 48), false);
    run_ui_tasks();
    window.frame();

    let size = window
        .tree
        .size_that_fits(window.root, elg_geometry::ProposedSize::default());

    assert_eq!(size, Size::new(64.0, 48.0));
}
