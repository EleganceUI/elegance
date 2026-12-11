//! The view of a video and its controls, over a player whose engine is made up.

mod common;

use common::Window;
use elg_core::ui_tasks::run_ui_tasks;
use elg_geometry::{ProposedSize, Rect, Size};
use elg_media::{EngineHost, MediaBackend, VideoEngine, VideoPlayer};
use elg_render::display::{Command, ContentMode, PixelFormat};
use elg_ui::{
    AccessNode, AccessRole, AccessTree, AccessibilityAction, AccessibilityActionKind, IntoView,
    VideoControls, VideoView, build_accessibility_tree, perform_access_request,
};
use std::sync::{Arc, Mutex};

/// The queue of tasks for the UI thread is the process's: the tests that run it take turns.
static QUEUE: Mutex<()> = Mutex::new(());

/// A video that plays nothing: it keeps what it is asked, and the host it must report to.
#[derive(Default)]
struct Seen {
    host: Mutex<Option<EngineHost>>,
}

struct Idle;

impl VideoEngine for Idle {
    fn play(&mut self) {}

    fn pause(&mut self) {}

    fn seek(&mut self, _: f64) {}

    fn set_volume(&mut self, _: f32) {}

    fn set_muted(&mut self, _: bool) {}

    fn set_looping(&mut self, _: bool) {}

    fn position(&self) -> Option<f64> {
        None
    }
}

struct Backend(Arc<Seen>);

impl MediaBackend for Backend {
    fn open_video(&self, _: &str, host: EngineHost) -> Result<Box<dyn VideoEngine>, String> {
        *self.0.host.lock().unwrap() = Some(host);

        Ok(Box::new(Idle))
    }
}

fn player() -> (VideoPlayer, EngineHost) {
    let seen = Arc::new(Seen::default());
    let backend: Arc<dyn MediaBackend> = Arc::new(Backend(seen.clone()));
    let player = VideoPlayer::with_backend(&backend, "clip.mp4");
    let host = seen.host.lock().unwrap().clone().unwrap();

    (player, host)
}

fn frame_size(window: &Window) -> Size {
    window
        .tree
        .size_that_fits(window.root, ProposedSize::default())
}

fn tree_of(window: &Window) -> AccessTree {
    build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(400.0, 100.0),
        window.focus.focused(),
    )
}

fn with_role(tree: &AccessTree, role: AccessRole) -> Vec<&AccessNode> {
    tree.nodes
        .iter()
        .filter(|node| node.info.role == role)
        .collect()
}

fn click(window: &Window, tree: &AccessTree, node: &AccessNode) {
    assert!(perform_access_request(
        &window.tree,
        window.root,
        &window.focus,
        tree,
        node.id,
        &AccessibilityAction::new(AccessibilityActionKind::Click),
    ));
}

#[test]
fn a_video_view_fits_the_picture_unless_it_is_told_to_fill_and_clip() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let (player, _host) = player();
    let fit = Window::fill(VideoView::new(&player).into_view());
    let commands = fit.tree.paint(fit.root, 1.0).commands;
    let Command::Video(video) = &commands[1] else {
        panic!("{commands:?}");
    };

    assert_eq!(video.content_mode, Some(ContentMode::Fit));
    assert_eq!(video.uv, Rect::new(0.0, 0.0, 1.0, 1.0));

    let fill = Window::fill(VideoView::new(&player).mode(ContentMode::Fill).into_view());
    let commands = fill.tree.paint(fill.root, 1.0).commands;

    assert!(matches!(commands[1], Command::Clip(_)), "{commands:?}");
}

#[test]
fn the_view_is_320_by_180_until_the_video_has_a_picture_and_then_the_size_of_it() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let (player, host) = player();
    let mut window = Window::fill(VideoView::new(&player).into_view());

    assert_eq!(frame_size(&window), Size::new(320.0, 180.0));

    host.frames()
        .push(PixelFormat::Bgra, 64, 48, vec![0; 64 * 48 * 4], false);
    run_ui_tasks();
    window.frame();

    assert_eq!(frame_size(&window), Size::new(64.0, 48.0));
    assert_eq!(player.natural_size(), Size::new(64.0, 48.0));
}

#[test]
fn a_view_keeps_its_player_when_the_app_lets_go_of_it() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let (player, host) = player();
    let mut window = Window::fill(VideoView::new(&player).into_view());

    drop(player);
    host.frames()
        .push(PixelFormat::Bgra, 32, 24, vec![0; 32 * 24 * 4], false);
    run_ui_tasks();
    window.frame();

    assert_eq!(frame_size(&window), Size::new(32.0, 24.0));
}

#[test]
fn the_controls_name_their_buttons_by_what_they_will_do_and_the_buttons_do_it() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let (player, _host) = player();
    let window = Window::fill(VideoControls::new(&player).into_view());
    let tree = tree_of(&window);
    let buttons = with_role(&tree, AccessRole::Button);
    let labels: Vec<&str> = buttons.iter().map(|b| b.info.label.as_str()).collect();

    assert_eq!(labels, ["Play", "Mute"]);

    click(&window, &tree, buttons[0]);

    assert!(player.is_playing());

    click(&window, &tree, buttons[1]);

    assert!(player.is_muted());

    // Named by what they will do now.
    let tree = tree_of(&window);
    let labels: Vec<String> = with_role(&tree, AccessRole::Button)
        .iter()
        .map(|b| b.info.label.clone())
        .collect();

    assert_eq!(labels, ["Pause", "Unmute"]);
}

#[test]
fn the_controls_show_the_time_and_the_length_and_the_scrubber_says_where_it_is() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let (player, host) = player();
    let mut window = Window::fill(VideoControls::new(&player).into_view());
    let texts = |window: &mut Window| -> Vec<String> {
        // What the text says is brought up to date by the effects of a frame.
        window.frame();

        let tree = tree_of(window);

        with_role(&tree, AccessRole::Label)
            .iter()
            .map(|node| node.info.label.clone())
            .collect()
    };

    assert_eq!(texts(&mut window), ["0:00 / 0:00"]);

    host.set_duration(3725.0);
    run_ui_tasks();
    player.seek(65.0);

    assert_eq!(texts(&mut window), ["1:05 / 1:02:05"]);

    let tree = tree_of(&window);
    let slider = with_role(&tree, AccessRole::Slider)[0];

    assert_eq!(slider.info.label, "Position");
    assert_eq!(slider.info.value, "1:05 of 1:02:05");
}

#[test]
fn the_controls_say_that_a_video_cannot_be_played_when_it_cannot() {
    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let (player, host) = player();
    let mut window = Window::fill(VideoControls::new(&player).into_view());

    host.set_error("the file is not a video");
    run_ui_tasks();
    window.frame();

    let tree = tree_of(&window);
    let labels: Vec<&str> = with_role(&tree, AccessRole::Label)
        .iter()
        .map(|node| node.info.label.as_str())
        .collect();

    assert_eq!(labels, ["Can't play this video"]);
}
